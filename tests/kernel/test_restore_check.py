#!/usr/bin/env python3
"""Tests of the restore rig's stand-in (restore_agent.py) and check
(restore_check.py), with no kernel: the plans, the parsers, the check's
judgements, and the stand-in's whole restore and browse run against a
pool kept in memory (FakeZfs), which answers the commands it runs."""
import json
import os
import shutil
import sys
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import restore_agent as ra  # noqa: E402
import restore_check as rc  # noqa: E402

T = 'skz-1'
POOL = 'skzcut'


def member(name, sguid, local=None, kind='filesystem', guid=None):
    return {'guid': str(guid or sguid + 1000), 'local': local or {}, 'name': name,
            'snapshot_guid': str(sguid), 'type': kind}


def manifest_bytes(members, snapshot=T, pool=POOL):
    m = {'createtxg': 40, 'format': 'skyzfs-manifest', 'members': members, 'pool': pool,
         'pool_guid': '777', 'snapshot': snapshot, 'version': 1}
    return json.dumps(m, sort_keys=True, separators=(',', ':')).encode()


# The course's pool at T, as the manifest gives it.
AT_T = [member(POOL, 1, {'mountpoint': '/skzcut', 'compression': 'off', 'skz:tag': 'root'}),
        member(POOL + '/a', 2, {'compression': 'lz4'}),
        member(POOL + '/a/b', 3),
        member(POOL + '/m', 4, {'mountpoint': '/skz-m'}),
        member(POOL + '/m/i', 5),
        member(POOL + '/r', 6),
        member(POOL + '/v', 7)]


class FakeZfs:
    """A pool on node B after a cut later than T: the members renamed and
    moved as the course does, datasets made after T, properties changed,
    a newer snapshot held with the agent's tag. It answers the stand-in's
    commands and keeps what they change, and refuses what ZFS refuses
    that the stand-in could get wrong: a mountpoint set or inherited
    mounts the dataset and those that inherit it (libzfs's change list,
    seen on the kernel in #200's first run), `zfs mount` of a mounted
    dataset fails, a rollback past a later snapshot needs -r, a destroy
    of a dataset with children or snapshots needs -r, a held snapshot is
    not destroyed. Every mount is kept with its place under the altroot,
    as the mount table has it."""

    def __init__(self, work, alt, logs=('900',)):
        self.work = work
        self.alt = alt
        self.pool = POOL
        self.guid = '777'
        self.logs = list(logs)
        self.imported = False
        self.readonly = False
        self.fail_export = False
        # zfs set canmount=on does not mount the dataset, as on ZFS 2.4.1
        # (#200's kernel runs: 0 of 7 by canmount, 7 by zfs mount); True
        # is a zfs that does, where the mount step has nothing left to do.
        self.canmount_mounts = False
        # A zfs that mounts on any mountpoint change, -u and canmount=off
        # notwithstanding: what the rig's pin d_restore_early is for.
        self.mounts_regardless = False
        self.manifest = AT_T
        self.mounted = {}  # source -> mount point (under the altroot)
        # name -> {'local': {}, 'snaps': [(snap, guid, content)], 'content': str}
        d = {}

        def add(name, local, snaps):
            d[name] = {'local': dict(local), 'snaps': list(snaps), 'content': 'later:' + name,
                       'guid': 5000 + len(d)}
        add(POOL, {'mountpoint': '/skzcut', 'compression': 'off', 'skz:tag': 'later'},
            [(T, 1, 't:' + POOL), ('skz-later', 101, 'later')])
        add(POOL + '/a', {'compression': 'off'}, [(T, 2, 't:skzcut/a'), ('skz-later', 102, 'later')])
        add(POOL + '/a/b', {'compression': 'gzip', 'quota': '1073741824'}, [(T, 3, 't:skzcut/a/b'), ('skz-later', 103, 'later')])
        add(POOL + '/a/c', {}, [('skz-later', 108, 'later')])
        add(POOL + '/m', {'mountpoint': '/skz-m2'}, [(T, 4, 't:skzcut/m'), ('skz-later', 104, 'later')])
        add(POOL + '/m/i', {'mountpoint': '/skz-i'}, [(T, 5, 't:skzcut/m/i'), ('skz-later', 105, 'later')])
        add(POOL + '/r2', {'skz:new': '1'}, [(T, 6, 't:skzcut/r'), ('skz-later', 106, 'later')])
        add(POOL + '/new', {}, [('skz-later', 109, 'later')])
        add(POOL + '/new/v', {}, [(T, 7, 't:skzcut/v'), ('skz-later', 107, 'later')])
        self.ds = d
        self.holds = {f'{n}@skz-later': {'skyzfs-publish'} for n in d}
        self.holds[POOL + '@' + T] = {'skyzfs-publish'}
        self.calls = []

    # What a command sees.
    def mountpoint(self, name):
        if 'mountpoint' in self.ds[name]['local']:
            return self.ds[name]['local']['mountpoint']
        if '/' not in name:
            return '/' + name
        parent, leaf = name.rsplit('/', 1)
        return self.mountpoint(parent).rstrip('/') + '/' + leaf

    def place(self, name):
        return self.alt + self.mountpoint(name)

    def rename_pool(self, new):
        old = self.pool
        if new == old:
            return
        self.ds = {new + k[len(old):]: v for k, v in self.ds.items()}
        self.holds = {new + k[len(old):]: v for k, v in self.holds.items()}
        self.pool = new

    def snaps(self):
        return [(f'{n}@{s}', g, 40 if s == T else 60) for n in sorted(self.ds) for s, g, _c in self.ds[n]['snaps']]

    def zfs_mounts(self, pool):
        out = [(src, mp, ['ro'] if self.readonly else ['rw']) for src, mp in self.mounted.items()
               if src == pool or src.startswith(pool + '/') or src.startswith(pool + '@')]
        return sorted(out, key=lambda x: (-x[1].rstrip('/').count('/'), x[1]))

    def canmount(self, name):
        return self.ds[name]['local'].get('canmount', 'on')

    def remount(self, name):
        """A mountpoint changed on name: it and those that inherit it
        mount, where canmount is on (libzfs's changelist)."""
        if self.readonly:
            return
        for k in sorted(self.ds):
            if k == name or (k.startswith(name + '/') and 'mountpoint' not in self.ds[k]['local']):
                if self.canmount(k) == 'on' or self.mounts_regardless:
                    self.mounted[k] = self.place(k)

    def run(self, cmd, timeout=300):
        self.calls.append(cmd)
        c = list(cmd)
        if c[0].endswith('nodeb'):
            return self.nodeb(c)
        if c[0] == 'losetup':
            return 0, '/dev/loop9\n', ''
        if c[0] == 'zpool':
            return self.zpool(c[1:])
        if c[0] == 'zfs':
            return self.zfs(c[1:])
        if c[0] == 'mount':
            src, target = c[-2], c[-1]
            self.mounted[src] = target
            return 0, '', ''
        if c[0] == 'umount':
            for k in [k for k, v in self.mounted.items() if v == c[1]]:
                del self.mounted[k]
            return 0, '', ''
        return 1, '', f'fake: no {c[0]}'

    def nodeb(self, c):
        if c[1] == 'snap-row':
            out = c[c.index('--out') + 1]
            with open(out, 'wb') as fh:
                fh.write(manifest_bytes(self.manifest))
            return 0, ('ref\tabcd\t3\nsnaprow\t' + 'aa' * 16 + '\t2\t50\t' + 'cc' * 32 + '\t' + 'dd' * 16
                       + '\t400\t' + 'ee' * 32 + '\nmanifest\t400\t' + 'ee' * 32 + '\tmatches\n'), ''
        if c[1] == 'get':
            out = c[c.index('--out') + 1]
            with open(out, 'wb') as fh:
                fh.write(b'\0' * 4096)
            return 0, 'got\n', ''
        return 2, '', 'fake nodeb'

    def zpool(self, c):
        if c[0] == 'import':
            assert not self.imported, 'imported twice'
            want = c[-2]
            assert want in (self.guid,), f'import of {want}, the pool is {self.guid}'
            if self.logs and '-m' not in c:
                return 1, '', 'missing log device'
            self.readonly = 'readonly=on' in c
            self.rename_pool(c[-1])
            self.imported = True
            return 0, '', ''
        if c[0] == 'status':
            text = (f'  pool: {self.pool}\nconfig:\n\n\tNAME\tSTATE\n\t{self.pool}\tONLINE\n\t  12345\tONLINE\n')
            if self.logs:
                text += '\tlogs\t\n' + ''.join(f'\t  {g}\tUNAVAIL\n' for g in self.logs)
            return 0, text + '\nerrors: No known data errors\n', ''
        if c[0] == 'remove':
            self.logs.remove(c[2])
            return 0, '', ''
        if c[0] == 'add':
            assert not self.readonly and c[-2] == 'log', c
            self.logs.append('950')
            return 0, '', ''
        if c[0] == 'reguid':
            self.guid = '888'
            return 0, '', ''
        if c[0] == 'get':
            return 0, self.guid + '\n', ''
        if c[0] == 'export':
            if self.fail_export:
                return 1, '', 'pool is busy'
            self.imported = False
            self.mounted = {}
            return 0, '', ''
        if c[0] == 'list':
            return (0, self.pool + '\n', '') if self.imported else (1, '', 'no such pool')
        return 1, '', 'fake zpool'

    def zfs(self, c):
        assert self.imported, f'zfs {c} with no pool'
        if c[0] == 'list' and 'snapshot' in c:
            return 0, ''.join(f'{n}\t{g}\t{t}\n' for n, g, t in self.snaps()), ''
        if c[0] == 'list':
            return 0, ''.join(n + '\n' for n in sorted(self.ds)), ''
        if c[0] == 'holds':
            return 0, ''.join(f'{s}\t{t}\tnow\n' for s in c[2:] for t in sorted(self.holds.get(s, ()))), ''
        if c[0] == 'release':
            self.holds[c[2]].discard(c[1])
            return 0, '', ''
        ro = self.readonly
        if c[0] == 'rename':
            assert not ro
            src, dst = c[-2], c[-1]
            assert dst not in self.ds and src in self.ds, (src, dst)
            assert dst.rsplit('/', 1)[0] in self.ds, f'no parent of {dst}'
            assert '-u' in c, 'a rename without -u remounts'
            moved = {k: v for k, v in self.ds.items() if k == src or k.startswith(src + '/')}
            for k in moved:
                del self.ds[k]
                self.ds[dst + k[len(src):]] = moved[k]
            self.holds = {(dst + k[len(src):] if k.split('@')[0] == src or k.startswith(src + '/') else k): v
                          for k, v in self.holds.items()}
            return 0, '', ''
        if c[0] == 'destroy':
            d = c[-1]
            gone = [k for k in self.ds if k == d or k.startswith(d + '/')]
            if '-r' not in c and (len(gone) > 1 or self.ds[d]['snaps']):
                return 1, '', f'cannot destroy {d}: filesystem has children or snapshots'
            for k in gone:
                for s, _g, _c in self.ds[k]['snaps']:
                    if self.holds.get(f'{k}@{s}'):
                        return 1, '', f'{k}@{s} is held'
            for k in gone:
                del self.ds[k]
                self.mounted.pop(k, None)
            return 0, '', ''
        if c[0] == 'get' and '-s' in c:
            ds = self.ds[c[-1]]
            out = ''
            for k, v in sorted(ds['local'].items()):
                out += f'{k}\t{self.alt + v if k == "mountpoint" else v}\n'
            return 0, out, ''
        if c[0] == 'get':
            n = c[-1]
            return 0, f'mountpoint\t{self.place(n)}\ntype\tfilesystem\ncanmount\t{self.canmount(n)}\n', ''
        if c[0] == 'set':
            assert not ro
            args = [x for x in c[1:] if x != '-u']
            k, v = args[0].split('=', 1)
            ds = args[1]
            if k in ra.NOT_INHERITED and v == 'none':
                self.ds[ds]['local'].pop(k, None)  # 0, the default
                return 0, '', ''
            self.ds[ds]['local'][k] = v
            if k == 'canmount' and v == 'off':
                self.mounted.pop(ds, None)
            elif k == 'canmount' and v == 'on' and self.canmount_mounts and ds not in self.mounted:
                self.mounted[ds] = self.place(ds)
            elif k == 'mountpoint' and ('-u' not in c or self.mounts_regardless):
                self.remount(ds)
            return 0, '', ''
        if c[0] == 'inherit':
            assert not ro
            if c[1] in ra.NOT_INHERITED + ('canmount',):
                return 1, '', f"'{c[1]}' property cannot be inherited"
            del self.ds[c[2]]['local'][c[1]]
            if c[1] == 'mountpoint':
                self.remount(c[2])
            return 0, '', ''
        if c[0] == 'rollback':
            assert not ro
            n, s = c[-1].split('@')
            snaps = self.ds[n]['snaps']
            i = [x[0] for x in snaps].index(s)
            if snaps[i + 1:] and '-r' not in c:
                return 1, '', f'cannot rollback to {c[-1]}: more recent snapshots exist; use -r'
            for later, _g, _c in snaps[i + 1:]:
                if self.holds.get(f'{n}@{later}'):
                    return 1, '', f'{n}@{later} is held'
            self.ds[n]['content'] = snaps[i][2]
            self.ds[n]['snaps'] = snaps[:i + 1]
            return 0, '', ''
        if c[0] == 'mount':
            if c[-1] in self.mounted:
                return 1, '', f"cannot mount '{c[-1]}': filesystem already mounted"
            self.mounted[c[-1]] = self.place(c[-1])
            return 0, '', ''
        if c[0] == 'unmount':
            if c[-1] not in self.mounted:
                return 1, '', f"cannot unmount '{c[-1]}': not currently mounted"
            del self.mounted[c[-1]]
            return 0, '', ''
        return 1, '', f'fake zfs: {c}'

    # What the check's Node would see of it, with node A's files (facts()).
    def seen_restore(self, f):
        mounts = self.zfs_mounts(self.pool)
        digest = {}
        for src, _mp, _o in mounts:
            if '@' in src:
                continue
            c = self.ds[src]['content']
            n = c[2:] if c.startswith('t:') else None
            digest[src] = dict(f['digest'][n]) if n else {'later': 'x'}
        return {'datasets': sorted(self.ds), 'snapshots': sorted(s for s, _g, _t in self.snaps()),
                'holds': [(s, t) for s, ts in sorted(self.holds.items()) for t in sorted(ts)
                          if s.split('@')[0] in self.ds],
                'local': {n: dict(v['local']) for n, v in self.ds.items() if v['local']},
                'mounts': mounts, 'digest': digest, 'logs': list(self.logs)}

    def seen_browse(self, f):
        mounts = self.zfs_mounts(self.pool)
        guids, digest = {}, {}
        for src, mp, _o in mounts:
            ds, _, snap = src.partition('@')
            if snap:
                g, c = [(g, c) for s, g, c in self.ds[ds]['snaps'] if s == snap][0]
            else:
                g, c = self.ds[ds]['guid'], self.ds[ds]['content']
            guids[src] = g
            n = c[2:] if c.startswith('t:') else None
            digest[mp] = dict(f['digest'][n]) if n else {'later': 'x'}
        return {'readonly': 'on' if self.readonly else 'off', 'mounts': mounts, 'guids': guids, 'digest': digest}


class StandTests(unittest.TestCase):
    def setUp(self):
        self.work = tempfile.mkdtemp(prefix='restore-test-')
        self.alt = os.path.join(self.work, 'alt')
        self.fake = FakeZfs(self.work, self.alt)
        self.saved = (ra.run, ra.emit, ra.zfs_mounts)
        ra.run = self.fake.run
        ra.zfs_mounts = lambda pool: self.fake.zfs_mounts(pool)
        self.out = []
        ra.emit = self.out.append

    def tearDown(self):
        ra.run, ra.emit, ra.zfs_mounts = self.saved
        shutil.rmtree(self.work)

    def stand(self, cmd='restore', pool='skzr', skip=(), head=False):
        return ra.Stand({'cmd': cmd, 'nodeb': '/x/skyzfs-nodeb', 'endpoint': 'e', 'bucket': 'b',
                         'volume': 'cut-rlater', 'snapshot': T, 'pool': pool, 'altroot': self.alt,
                         'work': self.work, 'skip': list(skip), 'head': head})

    def steps(self):
        return [ln.split()[1] for ln in self.out if ln.startswith('step ')]

    def fact(self, key):
        got = [ln.split()[2:] for ln in self.out if ln.startswith(f'fact {key} ')]
        self.assertEqual(len(got), 1, key)
        return got[0]

    def test_restore_brings_back_t(self):
        self.stand().restore()
        f = self.fake
        self.assertEqual(sorted(f.ds), sorted('skzr' + m['name'][len(POOL):] for m in AT_T))
        for m in AT_T:
            n = 'skzr' + m['name'][len(POOL):]
            # canmount=on, which the mount step sets, is the one local
            # property more than at T (the lead's ruling on design §5.4).
            self.assertEqual(f.ds[n]['local'], dict(m['local'], canmount='on'), n)
            self.assertEqual(f.ds[n]['content'], 't:' + m['name'], n)
            self.assertEqual([s for s, _g, _c in f.ds[n]['snaps']], [T], n)
        self.assertEqual({k for k, v in f.holds.items() if v}, set())
        self.assertEqual(f.mounted['skzr/m/i'], self.alt + '/skz-m/i')
        self.assertEqual(f.mounted['skzr'], self.alt + '/skzcut')
        self.assertEqual(len(f.mounted), len(AT_T))
        self.assertEqual(self.steps(), list(ra.RESTORE_STEPS))
        self.assertIn('fact logs_removed 1 900', self.out)
        self.assertIn('fact pool_guid 777 888', self.out)
        self.assertEqual(f.logs, ['950'])
        self.assertEqual(self.fact('log_added'), ['/dev/loop9'])
        self.assertEqual(self.fact('members_missing'), ['0'])
        self.assertFalse(os.path.exists('/alt/skzcut'), 'nothing outside the test\'s altroot')

    def test_properties_under_canmount_off_mount_nothing(self):
        # The lead's ruling on design §5.4 (#200's kernel run: a mountpoint
        # set or inherited mounted at once): canmount=off on every member
        # before any property, sets with -u, quota set to none (it cannot
        # be inherited), canmount set back after the rollback, parents
        # first, and each mounted with zfs mount (canmount=on mounts
        # nothing).
        self.stand().restore()
        self.assertEqual(self.fact('canmount_off'), [str(len(AT_T))])
        self.assertEqual(self.fact('mounted_early'), ['0'])
        self.assertEqual(self.fact('unmounted_early'), ['0'])
        calls = [c for c in self.fake.calls if c[0] == 'zfs']
        offs = [i for i, c in enumerate(calls) if c[1:3] == ['set', 'canmount=off']]
        props = [i for i, c in enumerate(calls) if c[1] in ('set', 'inherit') and 'canmount' not in c[-2]]
        self.assertEqual(len(offs), len(AT_T))
        self.assertLess(max(offs), min(props))
        self.assertTrue(all(c[2] == '-u' for c in calls if c[1] == 'set' and not c[2].startswith('canmount=')))
        self.assertIn(['zfs', 'set', '-u', 'quota=none', 'skzr/a/b'], calls)
        self.assertFalse([c for c in calls if c[1] == 'inherit' and c[2] in ra.NOT_INHERITED + ('canmount',)])
        rollback = max(i for i, c in enumerate(calls) if c[1] == 'rollback')
        ons = [c[-1] for c in calls[rollback:] if c[1:3] == ['set', 'canmount=on']]
        self.assertEqual(len(ons), len(AT_T))
        self.assertLess(ons.index('skzr'), ons.index('skzr/a'))
        self.assertLess(ons.index('skzr/a'), ons.index('skzr/a/b'))
        self.assertLess(ons.index('skzr/m'), ons.index('skzr/m/i'))
        self.assertNotIn(['zfs', 'mount'], [c[:2] for c in calls[:rollback]])
        self.assertEqual(self.fact('mounted'), [str(len(AT_T)), 'by_canmount', '0', 'explicit', str(len(AT_T))])
        mounts = [c[-1] for c in calls[rollback:] if c[1] == 'mount']
        self.assertEqual(len(mounts), len(AT_T))
        self.assertLess(mounts.index('skzr'), mounts.index('skzr/a'))
        self.assertLess(mounts.index('skzr/m'), mounts.index('skzr/m/i'))

    def test_a_zfs_that_mounts_regardless_is_named_and_undone(self):
        # The pin: were a mountpoint set (even with -u) or inherited to
        # mount under canmount=off, each is named with the command that
        # mounted it, unmounted before the rollback, and d_restore_early
        # fails.
        self.fake.mounts_regardless = True
        self.stand().restore()
        self.assertEqual(self.fact('mounted_early'), ['2', 'skzr/m=set:mountpoint:skzr/m',
                                                      'skzr/m/i=inherit:mountpoint:skzr/m/i'])
        self.assertEqual(self.fact('unmounted_early'), ['2', 'skzr/m/i', 'skzr/m'])
        f = facts()
        seen = self.fake.seen_restore(f)
        seen['early'] = rc.mounted_early('\n'.join(self.out))
        judged = rc.judge_restore(f, seen, 'skzr', self.alt)[0]
        self.assertEqual(sorted(k for k, v in judged.items() if v), ['d_restore_early'])

    def test_canmount_is_the_manifests(self):
        # A member with canmount=noauto at T gets it back and is not
        # mounted; the others get on.
        self.fake.manifest = [dict(m, local=dict(m['local'], canmount='noauto')) if m['name'] == POOL + '/r' else m
                              for m in AT_T]
        self.stand().restore()
        self.assertEqual(self.fake.ds['skzr/r']['local'].get('canmount'), 'noauto')
        self.assertNotIn('skzr/r', self.fake.mounted)
        self.assertEqual(self.fake.ds['skzr/a']['local'].get('canmount'), 'on')
        self.assertEqual(self.fact('mounted')[0], str(len(AT_T) - 1))

    def test_a_zfs_whose_canmount_mounts_leaves_the_mount_step_nothing(self):
        self.fake.canmount_mounts = True
        self.stand().restore()
        self.assertEqual(self.fact('mounted'), [str(len(AT_T)), 'by_canmount', str(len(AT_T)), 'explicit', '0'])
        self.assertEqual(len(self.fake.mounted), len(AT_T))
        self.assertFalse([c for c in self.fake.calls if c[:2] == ['zfs', 'mount']])

    def test_step_lines_are_monotonic(self):
        self.stand().restore()
        got, bad = rc.steps('\n'.join(self.out), ra.RESTORE_STEPS)
        self.assertEqual(bad, [])
        self.assertEqual(len(got), len(ra.RESTORE_STEPS))

    def test_each_skip_leaves_its_mark(self):
        for skip, look in (('rollback', lambda f: f.ds['skzr/a']['content'] == 'later:skzcut/a'),
                           ('destroys', lambda f: 'skzr/new' in f.ds),
                           ('renames', lambda f: 'skzr/r' not in f.ds),
                           ('properties', lambda f: f.ds['skzr/m']['local'].get('mountpoint') == '/skz-m2')):
            with self.subTest(skip=skip):
                self.fake.__init__(self.work, self.alt)
                self.out.clear()
                self.stand(skip=[skip]).restore()
                self.assertTrue(look(self.fake), skip)
                self.assertNotIn(skip, self.steps())

    def test_controls_make_the_expected_lines_fail(self):
        # EXPECTED against the stand-in on the course's pool, each control
        # run as the check runs it: the lines it catches are the table's.
        f = facts()
        for key, cmd, extra in rc.CONTROLS:
            with self.subTest(control=key):
                self.fake.__init__(self.work, self.alt)
                self.out.clear()
                a = ra.parse([cmd, '--nodeb', '/x/skyzfs-nodeb', '--endpoint', 'e', '--bucket', 'b', '--volume',
                              'cut-rlater', '--snapshot', T, '--pool', 'skzc', '--altroot', self.alt,
                              '--work', self.work] + extra)
                s = ra.Stand(a)
                s.restore() if cmd == 'restore' else s.browse()
                if cmd == 'restore':
                    seen = self.fake.seen_restore(f)
                    seen['early'] = rc.mounted_early('\n'.join(self.out))
                    judged = rc.judge_restore(f, seen, 'skzc', self.alt)[0]
                else:
                    judged = rc.judge_browse(f, self.fake.seen_browse(f), 'skzc', self.alt)
                self.assertEqual(rc.judge_control(key, 0, '', judged), ('CAUGHT', f'by {" ".join(rc.EXPECTED[key])}'),
                                 {k: v for k, v in judged.items() if v})
                if key == 'ctl_early':
                    # Caught by the import's mount alone: canmount=off
                    # unmounts it, and nothing else mounts early.
                    self.assertEqual(seen['early'], ['skzc=import'])
                    self.assertEqual(self.fact('unmounted_early'), ['0'])
                if key == 'ctl_unguarded':
                    # Caught by the looks after a set and an inherit, on
                    # the mounts the ruling is about (run 47012872868).
                    self.assertEqual(seen['early'], ['skzc/m=set:mountpoint:skzc/m',
                                                     'skzc/m/i=inherit:mountpoint:skzc/m/i'])
                    self.assertEqual(self.fact('canmount_off'), ['0'])

    def test_the_restore_and_browse_hold_on_the_fake(self):
        # Every line holds: the fake mounts on a mountpoint change, as the
        # kernel did in #200's first run, but not under canmount=off or
        # with -u, and not on canmount=on.
        f = facts()
        self.stand().restore()
        seen = self.fake.seen_restore(f)
        seen['early'] = rc.mounted_early('\n'.join(self.out))
        judged, note = rc.judge_restore(f, seen, 'skzr', self.alt)
        self.assertEqual(sorted(k for k, v in judged.items() if v), [])
        self.assertEqual(note, '7 of the 7 members with a place compared')
        self.assertEqual(len(rc.accepted_local(f, seen, 'skzr')), len(AT_T))
        self.assertEqual(rc.mount_fact('\n'.join(self.out)), '7 mounted: 0 by setting canmount, 7 with zfs mount')
        self.fake.__init__(self.work, self.alt)
        self.stand('browse', pool='skzr').browse()
        judged = rc.judge_browse(f, self.fake.seen_browse(f), 'skzr', self.alt)
        self.assertEqual({k: v for k, v in judged.items() if v}, {})

    def test_member_missing_is_left_out_and_named(self):
        # Design §5.4: a dataset destroyed with its snapshots between T and
        # the cut is not in the cut; the restore lists what it found @T on.
        del self.fake.ds[POOL + '/new/v']
        self.stand().restore()
        self.assertEqual(self.fact('members_missing'), ['1', 'skzcut/v'])
        self.assertNotIn('skzr/v', self.fake.ds)
        self.assertNotIn('skzr/new', self.fake.ds)

    def test_member_whose_parent_is_missing_is_refused(self):
        # The parent's @T is not in the cut but its child's is: the child
        # has nowhere to be renamed back to. Refused before any rename.
        self.fake.ds[POOL + '/a']['snaps'] = self.fake.ds[POOL + '/a']['snaps'][1:]
        with self.assertRaises(ra.Refused) as e:
            self.stand().restore()
        self.assertIn('skzcut/a/b:skzcut/a', str(e.exception))
        self.assertFalse([c for c in self.fake.calls if c[:2] == ['zfs', 'rename']])

    def test_unmount_early_takes_a_snapshot_mount(self):
        s = self.stand()
        s.restore()
        self.fake.mounted = {'skzr/m': self.alt + '/m', 'skzr/a@' + T: self.alt + '/snap'}
        s.unmount_early()
        self.assertEqual(self.fake.mounted, {})
        self.assertIn(['umount', self.alt + '/snap'], self.fake.calls)
        self.assertNotIn(['zfs', 'unmount', 'skzr/a@' + T], self.fake.calls)

    def test_root_t_elsewhere_is_refused(self):
        d = self.fake.ds
        d[POOL]['snaps'][0], d[POOL + '/a']['snaps'][0] = ((T, 2, 'x'), (T, 1, 'y'))
        with self.assertRaises(ra.Refused) as e:
            self.stand().restore()
        self.assertIn('root', str(e.exception))

    def test_root_t_missing_is_refused(self):
        self.fake.ds[POOL]['snaps'] = self.fake.ds[POOL]['snaps'][1:]
        with self.assertRaises(ra.Refused) as e:
            self.stand().restore()
        self.assertIn('root', str(e.exception))

    def test_members_fact_names_the_moved(self):
        self.stand().restore()
        line = self.fact('members')
        self.assertEqual(line[:3], ['7', 'moved', '2'])
        self.assertEqual(sorted(line[3:]), ['skzcut/r:skzr/r2', 'skzcut/v:skzr/new/v'])

    def test_other_hold_the_restore_destroys_is_refused(self):
        # A hold of another tag on a member's snapshot later than @T, or on
        # any snapshot of a dataset that is not a member: refused before
        # anything is renamed.
        for snap in (POOL + '@skz-later', POOL + '/new@skz-later'):
            with self.subTest(snap=snap):
                self.fake.__init__(self.work, self.alt)
                self.out.clear()
                self.fake.holds[snap].add('person')
                with self.assertRaises(ra.Refused) as e:
                    self.stand().restore()
                self.assertIn('person', str(e.exception))
                self.assertFalse([c for c in self.fake.calls if c[:2] == ['zfs', 'rename']])

    def test_other_hold_on_t_is_kept(self):
        self.fake.holds[POOL + '/a@' + T] = {'person'}
        self.stand().restore()
        self.assertEqual(self.fact('holds_other'), ['1', 'skzr/a@' + T + ':person'])
        self.assertEqual(self.fake.holds['skzr/a@' + T], {'person'})

    def test_mount_early_is_seen_at_the_import(self):
        a = ra.parse(['restore', '--nodeb', '/x/skyzfs-nodeb', '--endpoint', 'e', '--bucket', 'b', '--volume', 'v',
                      '--snapshot', T, '--pool', 'skzr', '--altroot', self.alt, '--work', self.work, '--mount-early'])
        ra.Stand(a).restore()
        # canmount=off unmounts it again at the members step.
        self.assertEqual(self.fact('mounted_early'), ['1', 'skzr=import'])
        self.assertEqual(self.fact('unmounted_early'), ['0'])
        self.assertEqual(self.fact('mounted')[0], str(len(AT_T)))

    def test_browse_mounts_each_t_read_only_at_its_place(self):
        self.stand('browse', pool='skzb').browse()
        f = self.fake
        self.assertTrue(f.readonly)
        self.assertEqual(f.guid, '888', 'a browse rewrites the GUID too')
        a = self.alt
        want = {'skzb@' + T: a + '/skzcut', 'skzb/a@' + T: a + '/skzcut/a', 'skzb/a/b@' + T: a + '/skzcut/a/b',
                'skzb/m@' + T: a + '/skz-m', 'skzb/m/i@' + T: a + '/skz-m/i', 'skzb/r2@' + T: a + '/skzcut/r',
                'skzb/new/v@' + T: a + '/skzcut/v'}
        self.assertEqual(f.mounted, want)
        self.assertEqual(self.steps(), list(ra.BROWSE_STEPS))
        mount_calls = [c for c in f.calls if c[0] == 'mount']
        self.assertTrue(all(c[c.index('-o') + 1] == 'ro' for c in mount_calls))

    def test_browse_head_mounts_the_live_datasets(self):
        self.stand('browse', pool='skzb', head=True).browse()
        self.assertTrue(all('@' not in s for s in self.fake.mounted))

    def test_browse_place_that_cannot_be_made(self):
        # The live m mounted read-only need not have the directory i had
        # at T (#200's first run): the control goes on without it, a
        # browse of the snapshots fails as an error.
        os.makedirs(self.alt + '/skz-m')
        with open(self.alt + '/skz-m/i', 'w'):
            pass
        self.stand('browse', pool='skzb', head=True).browse()
        self.assertEqual(self.fact('browse_unplaced'), ['skzcut/m/i', self.alt + '/skz-m/i'])
        self.fake.__init__(self.work, self.alt)
        with self.assertRaises(ra.Failed):
            self.stand('browse', pool='skzb').browse()

    def test_a_place_outside_the_altroot_is_refused(self):
        with self.assertRaises(ra.Refused):
            ra.under('/alt', '/../etc')
        self.assertEqual(ra.under('/alt/', '/skz-m/./i'), '/alt/skz-m/i')
        self.assertEqual(ra.under('/alt', '/'), '/alt')
        for rel in ('skz-m', '', 'none'):
            with self.subTest(place=rel), self.assertRaises(ra.Refused):
                ra.under('/alt', rel)

    def test_clean_lets_go_when_the_export_fails(self):
        self.stand().restore()
        self.fake.fail_export = True
        with self.assertRaises(ra.Failed):
            self.stand().clean()
        self.assertFalse(os.path.exists(os.path.join(self.work, 'loop')))
        self.assertFalse(os.path.exists(os.path.join(self.work, 'clone.img')))
        self.assertFalse(os.path.exists(os.path.join(self.work, 'log.img')))
        self.assertEqual(os.listdir(os.path.join(self.work, 'dev')), [], 'no link to a loop left')
        self.assertEqual(len([c for c in self.fake.calls if c[:2] == ['losetup', '-d']]), 2)

    def test_an_error_of_the_system_is_exit_2(self):
        saved = ra.Stand.restore
        ra.Stand.restore = lambda self: (_ for _ in ()).throw(OSError(30, 'Read-only file system'))
        try:
            got = ra.main(['restore', '--nodeb', 'n', '--endpoint', 'e', '--bucket', 'b', '--volume', 'v',
                           '--snapshot', T, '--pool', 'p', '--altroot', self.alt, '--work', self.work])
        finally:
            ra.Stand.restore = saved
        self.assertEqual(got, 2)


class PlanTests(unittest.TestCase):
    def test_manifest_parses_and_refuses(self):
        m = ra.parse_manifest(manifest_bytes(AT_T), T)
        self.assertEqual(m['pool'], POOL)
        self.assertEqual(m['pool_guid'], 777)
        self.assertEqual(m['members'][3][4], {'mountpoint': '/skz-m'})
        for bad in (b'nope', manifest_bytes(AT_T, snapshot='other'), manifest_bytes(AT_T[1:]),
                    manifest_bytes(AT_T).replace(b'"version":1', b'"version":2'),
                    manifest_bytes(AT_T).replace(b'skyzfs-manifest', b'other'),
                    manifest_bytes(AT_T).replace(b'"pool_guid":"777"', b'"pool_guid":"x"'),
                    manifest_bytes(AT_T).replace(b'"createtxg":40,', b''),
                    json.dumps({'format': 'skyzfs-manifest', 'version': 1, 'snapshot': T, 'pool': POOL,
                                'pool_guid': 1, 'createtxg': 1, 'members': {'a': 1}}).encode()):
            with self.assertRaises(ra.Refused):
                ra.parse_manifest(bad, T)

    def test_hex_values(self):
        self.assertEqual(ra.local_value('k', {'encoding': 'hex', 'value': '6361c3a9'}), 'caé')
        with self.assertRaises(ra.Refused):
            ra.local_value('k', {'encoding': 'hex', 'value': 'ff'})
        with self.assertRaises(ra.Refused):
            ra.local_value('k', 5)

    def test_mapped(self):
        self.assertEqual(ra.mapped('skzcut', 'skzcut', 'skzr'), 'skzr')
        self.assertEqual(ra.mapped('skzcut/a/b', 'skzcut', 'skzr'), 'skzr/a/b')
        with self.assertRaises(ra.Refused):
            ra.mapped('skzcutx/a', 'skzcut', 'skzr')

    def test_places(self):
        m = ra.parse_manifest(manifest_bytes(AT_T + [
            member(POOL + '/n', 8, {'mountpoint': 'none'}), member(POOL + '/n/k', 9),
            member(POOL + '/o', 10, {'canmount': 'off'}), member(POOL + '/o/k', 11),
            member(POOL + '/z', 12, kind='volume'), member(POOL + '/q', 13, {'canmount': 'noauto'})]), T)
        p = ra.places(m['members'], 'skzcut')
        self.assertEqual(p['skzcut/m/i'], '/skz-m/i')
        self.assertEqual(p['skzcut/a/b'], '/skzcut/a/b')
        self.assertIsNone(p['skzcut/n'])
        self.assertIsNone(p['skzcut/n/k'])
        self.assertIsNone(p['skzcut/o'])
        self.assertEqual(p['skzcut/o/k'], '/skzcut/o/k')
        self.assertIsNone(p['skzcut/z'])
        self.assertIsNone(p['skzcut/q'])
        m2 = ra.parse_manifest(manifest_bytes([member(POOL, 1), member(POOL + '/a', 2)]), T)
        self.assertEqual(ra.places(m2['members'], 'skzcut')['skzcut/a'], '/skzcut/a')

    def test_aside_deepest_first(self):
        plan = ra.aside_plan(['p', 'p/a', 'p/a/b', 'p/new/v', 'p/r2'], 'p')
        self.assertEqual([x[0] for x in plan], ['p/a/b', 'p/new/v', 'p/a', 'p/r2'])
        self.assertEqual(plan[0][1], 'p/skz-restore-1')
        self.assertNotIn('p', [x[0] for x in plan])

    def test_destroy_plan(self):
        got = ra.destroy_plan(['p', 'p/a', 'p/new', 'p/new/x', 'p/s-1/c', 'p/s-1'], {'p', 'p/a', 'p/s-1'})
        self.assertEqual(got, ['p/new', 'p/s-1/c'])

    def test_property_plan(self):
        sets, inherit = ra.property_plan({'a': '1', 'b': '2'}, {'a': '1', 'b': '3', 'c': '4'})
        self.assertEqual(sets, [('b', '2')])
        self.assertEqual(inherit, ['c'])
        # What cannot be inherited is set to none; canmount is the mount
        # step's, in the manifest or not.
        sets, inherit = ra.property_plan({'canmount': 'noauto', 'refquota': '5'},
                                         {'quota': '9', 'refquota': '5', 'reservation': '1', 'canmount': 'off',
                                          'refreservation': '2', 'c': '4'})
        self.assertEqual(sets, [('quota', 'none'), ('refreservation', 'none'), ('reservation', 'none')])
        self.assertEqual(inherit, ['c'])

    def test_local_as_restored(self):
        self.assertEqual(rc.local_as_restored({'canmount': 'on', 'quota': '0', 'a': '1'}, {'a': '1'}),
                         ({'a': '1'}, ['canmount=on', 'quota=0']))
        # Only what T lacks, and only on and none.
        self.assertEqual(rc.local_as_restored({'canmount': 'on'}, {'canmount': 'noauto'})[0], {'canmount': 'on'})
        self.assertEqual(rc.local_as_restored({'canmount': 'noauto'}, {})[0], {'canmount': 'noauto'})
        self.assertEqual(rc.local_as_restored({'quota': '9'}, {})[0], {'quota': '9'})
        self.assertEqual(rc.local_as_restored({'refquota': 'none'}, {'refquota': '5'})[0], {'refquota': 'none'})

    def test_mount_fact(self):
        self.assertEqual(rc.mount_fact('fact mounted 7 by_canmount 5 explicit 2\n'),
                         '7 mounted: 5 by setting canmount, 2 with zfs mount')
        self.assertIn('did not reach', rc.mount_fact('fact mounted 7\n'))

    def test_strip_altroot(self):
        self.assertEqual(ra.strip_altroot('/alt/skz-m', '/alt'), '/skz-m')
        self.assertEqual(ra.strip_altroot('/alt', '/alt/'), '/')
        self.assertEqual(ra.strip_altroot('/altx/a', '/alt'), '/altx/a')
        self.assertEqual(ra.strip_altroot('none', '/alt'), 'none')

    def test_log_devices(self):
        text = ('  pool: p\nconfig:\n\n\tNAME\t\tSTATE\n\tp\t\tONLINE\n\t  111\t\tONLINE\n'
                '\tlogs\t\n\t  222\t\tUNAVAIL\n\t  333\t\tONLINE\n\t    444\tONLINE\n'
                '\tcache\n\t  555\tONLINE\n\nerrors: No known data errors\n')
        self.assertEqual(ra.log_devices(text), ['222', '333'])
        mirror = ('\tp\tONLINE\n\t  111\tONLINE\n\tlogs\n\t  mirror-1\tONLINE\n\t    444\tONLINE\n'
                  '\t    445\tONLINE\n')
        self.assertEqual(ra.log_devices(mirror), ['mirror-1'])
        self.assertEqual(ra.log_devices('\tp\tONLINE\n\t  1\tONLINE\n'), [])

    def test_parse_args(self):
        base = ['--nodeb', 'n', '--endpoint', 'e', '--bucket', 'b', '--volume', 'v', '--snapshot', 't',
                '--pool', 'p', '--altroot', '/a', '--work', '/w']
        a = ra.parse(['restore'] + base + ['--skip', 'rollback'])
        self.assertEqual(a['skip'], ['rollback'])
        self.assertTrue(ra.parse(['browse'] + base + ['--head'])['head'])
        self.assertTrue(ra.parse(['restore'] + base + ['--mount-early'])['mount_early'])
        self.assertTrue(ra.parse(['restore'] + base + ['--unguarded'])['unguarded'])
        self.assertNotIn('unguarded', ra.parse(['restore'] + base))
        self.assertEqual(ra.parse(['clean', '--pool', 'p', '--work', '/w'])['pool'], 'p')
        for bad in (['restore'] + base + ['--skip', 'resolve'], ['browse'] + base + ['--skip', 'rollback'],
                    ['restore'] + base + ['--skip', 'aside'],
                    ['restore'] + base + ['--head'], ['browse'] + base + ['--mount-early'],
                    ['browse'] + base + ['--unguarded'],
                    ['restore'] + base[2:], ['other'], [],
                    ['restore'] + base + ['--pool', 'q']):
            with self.assertRaises(ValueError, msg=bad):
                ra.parse(bad)

    def test_snaprow_parse(self):
        s = ra.parse_snaprow('ref\tab\t1\nsnaprow\tnone\nmanifest\tnone\n')
        self.assertEqual(s['snaprow'], ['none'])
        self.assertEqual(rc.snaprow_group('snaprow\ts\t2\t50\tc\tid\t4\th\n'), 50)
        self.assertIsNone(rc.snaprow_group('snaprow\tnone\n'))
        self.assertIsNone(rc.snaprow_group('snaprow\ts\t2\tx\tc\tid\t4\th\n'))

    def test_blocking_holds(self):
        snaps = [('p@t', 1, 40), ('p@later', 2, 60), ('p/a@early', 3, 30), ('p/a@t', 4, 40), ('p/new@x', 5, 50)]
        found = [('q', 'p', 'p@t'), ('q/a', 'p/a', 'p/a@t')]
        others = [('p@t', 'k'), ('p@later', 'k'), ('p/a@early', 'k'), ('p/new@x', 'k')]
        self.assertEqual(ra.blocking_holds(others, snaps, found), ['p@later:k', 'p/new@x:k'])
        # A held snapshot that is not in the list is not known to be kept.
        self.assertEqual(ra.blocking_holds([('p/a@gone', 'k')], snaps, found), ['p/a@gone:k'])


def facts():
    files = {POOL: {'r1': 'h1'}, POOL + '/a': {'a1': 'h2'}, POOL + '/a/b': {'b1': 'h3'},
             POOL + '/m': {'m1': 'h4'}, POOL + '/m/i': {'i1': 'h5'}, POOL + '/r': {'q1': 'h6'},
             POOL + '/v': {'v1': 'h7'}}
    f = {'t': T, 'pool': POOL, 'later_txg': 48, 'synced_txg': 49, 't_txg': 40, 'logs': ['900']}
    f['datasets'] = {m['name']: ('filesystem', int(m['guid'])) for m in AT_T}
    f['local'] = {m['name']: dict(m['local']) for m in AT_T}
    f['snapguids'] = {m['name']: int(m['snapshot_guid']) for m in AT_T}
    f['digest'] = files
    mp = {}
    for m in AT_T:
        n = m['name']
        if 'mountpoint' in m['local']:
            mp[n] = (m['local']['mountpoint'], 'local')
        else:
            parent, leaf = n.rsplit('/', 1)
            mp[n] = (mp[parent][0] + '/' + leaf, 'inherited from ' + parent)
    f['mountpoints'] = mp
    return f


def seen_restore(f, pool='skzr', alt='/alt'):
    names = {n: pool + n[len(POOL):] for n in f['datasets']}
    return {'datasets': sorted(names.values()),
            'snapshots': sorted(x + '@' + T for x in names.values()),
            'holds': [],
            'local': {names[n]: dict(v) for n, v in f['local'].items() if v},
            'mounts': [(names[n], rc.under(alt, f['mountpoints'][n][0]), ['rw']) for n in f['datasets']],
            'digest': {names[n]: dict(f['digest'][n]) for n in f['datasets']},
            'logs': ['950']}


def seen_browse(f, pool='skzb', alt='/alt'):
    mounts = [(pool + n[len(POOL):] + '@' + T, rc.under(alt, f['mountpoints'][n][0]), ['ro'])
              for n in f['datasets']]
    return {'readonly': 'on', 'mounts': mounts,
            'guids': {pool + n[len(POOL):] + '@' + T: f['snapguids'][n] for n in f['datasets']},
            'digest': {rc.under(alt, f['mountpoints'][n][0]): dict(f['digest'][n]) for n in f['datasets']}}


class JudgeTests(unittest.TestCase):
    def test_a_good_restore_holds(self):
        f = facts()
        bad, note = rc.judge_restore(f, seen_restore(f), 'skzr', '/alt')
        self.assertEqual({k: v for k, v in bad.items() if v}, {})
        self.assertEqual(sorted(bad), ['d_restore_content', 'd_restore_early', 'd_restore_holds', 'd_restore_local',
                                       'd_restore_log', 'd_restore_mounts', 'd_restore_names', 'd_restore_snapshots'])
        self.assertEqual(note, '7 of the 7 members with a place compared')
        s = seen_restore(f)
        s['mounts'] = [m for m in s['mounts'] if m[0] != 'skzr/a']
        bad, note = rc.judge_restore(f, s, 'skzr', '/alt')
        self.assertEqual(note, '6 of the 7 members with a place compared')
        self.assertTrue(bad['d_restore_mounts'])

    def test_restore_plants_each_caught(self):
        f = facts()
        plants = {
            'd_restore_names': lambda s: s['datasets'].append('skzr/new'),
            'd_restore_snapshots': lambda s: s['snapshots'].append('skzr@skz-later'),
            'd_restore_holds': lambda s: s['holds'].append(('skzr@' + T, 'skyzfs-publish')),
            'd_restore_local': lambda s: s['local']['skzr/a'].update(compression='off'),
            'd_restore_mounts': lambda s: s['mounts'].__setitem__(3, ('skzr/m', '/alt/skz-m2', ['rw'])),
            'd_restore_content': lambda s: s['digest']['skzr/a/b'].update(b1='other'),
            'd_restore_log': lambda s: s.update(logs=[]),
            'd_restore_early': lambda s: s.update(early=['skzr/m=set:mountpoint:skzr/m']),
        }
        for line, plant in plants.items():
            with self.subTest(line=line):
                s = seen_restore(f)
                plant(s)
                bad = rc.judge_restore(f, s, 'skzr', '/alt')[0]
                self.assertTrue(bad[line], line)
                self.assertEqual([k for k, v in bad.items() if v], [line])
        s = seen_restore(f)
        s['local']['skzr/r'] = {'skz:new': '1'}
        self.assertTrue(rc.judge_restore(f, s, 'skzr', '/alt')[0]['d_restore_local'])
        s = seen_restore(f)
        s['datasets'].remove('skzr/v')
        self.assertTrue(rc.judge_restore(f, s, 'skzr', '/alt')[0]['d_restore_names'])
        # Anything else of the pool mounted: a snapshot, or a dataset
        # that is not a member.
        for stray in (('skzr@' + T, '/alt/x'), ('skzr/skz-restore-1', '/alt/skzcut/skz-restore-1')):
            s = seen_restore(f)
            s['mounts'].append(stray + (['ro'],))
            self.assertTrue(rc.judge_restore(f, s, 'skzr', '/alt')[0]['d_restore_mounts'], stray)
        s = seen_restore(f)
        s['logs'] = ['900']
        self.assertTrue(rc.judge_restore(f, s, 'skzr', '/alt')[0]['d_restore_log'])

    def test_default_root_mountpoint_maps_to_the_pool_name(self):
        f = facts()
        f['mountpoints'] = {n: ('/skzcut' + n[len(POOL):], 'default' if n == POOL else 'inherited from x')
                            for n in f['datasets']}
        self.assertEqual(rc.place_at_t(f, POOL + '/a', 'skzr'), '/skzr/a')
        self.assertEqual(rc.place_at_t(f, POOL + '/a', None), '/skzcut/a')
        f['mountpoints'][POOL] = ('/skzcut', 'local')
        self.assertEqual(rc.place_at_t(f, POOL + '/a', 'skzr'), '/skzcut/a')
        for v in ('off', 'noauto'):
            f['local'][POOL + '/a'] = {'canmount': v}
            self.assertIsNone(rc.place_at_t(f, POOL + '/a', 'skzr'), v)

    def test_a_good_browse_holds(self):
        f = facts()
        bad = rc.judge_browse(f, seen_browse(f), 'skzb', '/alt')
        self.assertEqual({k: v for k, v in bad.items() if v}, {})

    def test_browse_plants_each_caught(self):
        f = facts()
        plants = {
            'd_browse_readonly': lambda s: s.update(readonly='off'),
            'd_browse_live': lambda s: s['mounts'].append(('skzb/a', '/alt/x', ['ro'])),
            'd_browse_mounts': lambda s: s['guids'].update({'skzb/a@' + T: 99}),
            'd_browse_content': lambda s: s['digest']['/alt/skz-m'].pop('m1'),
        }
        s = seen_browse(f)
        s['mounts'].append(('skzb/a@other', '/alt/elsewhere', ['ro']))
        self.assertTrue(rc.judge_browse(f, s, 'skzb', '/alt')['d_browse_mounts'])
        for line, plant in plants.items():
            with self.subTest(line=line):
                s = seen_browse(f)
                plant(s)
                self.assertTrue(rc.judge_browse(f, s, 'skzb', '/alt')[line], line)
        s = seen_browse(f)
        s['mounts'][1] = ('skzb/a@' + T, '/alt/skzcut/a', ['rw'])
        self.assertTrue(rc.judge_browse(f, s, 'skzb', '/alt')['d_browse_mounts'])
        s = seen_browse(f)
        del s['mounts'][2]
        self.assertTrue(rc.judge_browse(f, s, 'skzb', '/alt')['d_browse_mounts'])

    def test_manifest_members(self):
        f = facts()
        m = ra.parse_manifest(manifest_bytes(AT_T), T)
        self.assertEqual(rc.manifest_members(f, m), [])
        f['snapguids'][POOL + '/a'] = 99
        f['local'][POOL + '/m'] = {}
        bad = rc.manifest_members(f, m)
        self.assertEqual(len(bad), 2)
        f = facts()
        f['datasets'][POOL + '/r'] = ('volume', f['datasets'][POOL + '/r'][1])
        f['datasets'][POOL + '/v'] = ('filesystem', 1)
        self.assertEqual(len(rc.manifest_members(f, m)), 2)

    def test_judge_cut(self):
        f = facts()  # T created at 40; the newer snapshot at 48, synced with its hold by 49
        lines, go = rc.judge_cut(None, f)
        self.assertEqual(([(k, v) for k, v, _d in lines], go), ([('cut_holds_t', 'ERROR')], False))
        lines, go = rc.judge_cut(39, f)
        self.assertEqual(([(k, v) for k, v, _d in lines], go), ([('cut_holds_t', 'ERROR')], False))
        self.assertIn('published without', lines[0][2])
        for g in (40, 48):
            lines, go = rc.judge_cut(g, f)
            self.assertEqual(([(k, v) for k, v, _d in lines], go),
                             ([('cut_holds_t', 'ok'), ('premise_later_cut', 'ERROR')], False), g)
        for g in (49, 60):
            lines, go = rc.judge_cut(g, f)
            self.assertEqual(([(k, v) for k, v, _d in lines], go),
                             ([('cut_holds_t', 'ok'), ('premise_later_cut', 'ok')], True), g)

    def test_judge_control_both_ways(self):
        want = rc.EXPECTED['ctl_rollback']
        judged = {k: (['x'] if k in want else []) for k in want + ('d_restore_names',)}
        self.assertEqual(rc.judge_control('ctl_rollback', 0, '', judged)[0], 'CAUGHT')
        one_fewer = dict(judged, d_restore_content=[])
        self.assertEqual(rc.judge_control('ctl_rollback', 0, '', one_fewer)[0], 'FAILED')
        one_more = dict(judged, d_restore_names=['x'])
        self.assertEqual(rc.judge_control('ctl_rollback', 0, '', one_more)[0], 'FAILED')
        self.assertEqual(rc.judge_control('ctl_rollback', 0, '', {k: [] for k in judged}),
                         ('FAILED', 'not caught: no line differs'))
        self.assertEqual(rc.judge_control('ctl_rollback', 1, 'boom', judged)[0], 'ERROR')
        # The early line is the restore's own and that of ctl_early and
        # ctl_unguarded: left out of the others' judgement, and judged in
        # theirs, where it is the only line.
        self.assertEqual(rc.judge_control('ctl_rollback', 0, '', dict(judged, d_restore_early=['x']))[0], 'CAUGHT')
        early = dict({k: [] for k in judged}, d_restore_early=['x'])
        for key in ('ctl_early', 'ctl_unguarded'):
            with self.subTest(control=key):
                self.assertEqual(rc.judge_control(key, 0, '', early), ('CAUGHT', 'by d_restore_early'))
                self.assertEqual(rc.judge_control(key, 0, '', dict(early, d_restore_early=[]))[0], 'FAILED')
                self.assertEqual(rc.judge_control(key, 0, '', dict(early, d_restore_local=['x']))[0], 'FAILED')
        self.assertEqual(rc.EARLY_CONTROLS, ('ctl_early', 'ctl_unguarded'))

    def test_mounted_early_and_set_u(self):
        self.assertEqual(rc.mounted_early('fact mounted_early 0\n'), [])
        self.assertEqual(rc.mounted_early('fact mounted_early 1 p/m=set:mountpoint:p/m\n'), ['p/m=set:mountpoint:p/m'])
        self.assertTrue(rc.mounted_early('step x 1 2\n'))
        self.assertTrue(rc.zfs_set_u('usage:\n\tset [-u] <property=value> ... <filesystem|volume|snapshot> ...\n'))
        self.assertFalse(rc.zfs_set_u('usage:\n\tset <property=value> ... <filesystem|volume|snapshot> ...\n'))
        self.assertEqual(sorted(rc.EXPECTED), sorted(k for k, _c, _e in rc.CONTROLS))

    def test_logs_removed(self):
        f = facts()
        self.assertEqual(rc.logs_removed('step x 1 2\nfact logs_removed 1 900\n', f), [])
        self.assertTrue(rc.logs_removed('fact logs_removed 0\n', f))
        self.assertTrue(rc.logs_removed('fact logs_removed 1 901\n', f))
        self.assertTrue(rc.logs_removed('step x 1 2\n', f))
        f['logs'] = []
        self.assertEqual(rc.logs_removed('fact logs_removed 0\n', f), [])

    def test_report_exit(self):
        r = rc.Report('x')
        self.assertEqual(r.rc, 0)
        r.holds('a', [], 'fine')
        r.put('b', 'INFO', 'i')
        self.assertEqual(r.rc, 0)
        r.holds('c', ['wrong'], '', 'ERROR')
        self.assertEqual(r.rc, 2)
        r.holds('d', ['wrong'], '')
        self.assertEqual(r.rc, 1, 'a verdict wins over the rig\'s error')
        self.assertEqual([ln.split('\t')[1] for ln in r.lines], ['ok', 'INFO', 'ERROR', 'FAILED'])
        r = rc.Report('x')
        r.put('e', 'ERROR', 'e')
        r.put('f', 'CAUGHT', 'by y')
        self.assertEqual(r.rc, 2)

    def test_course_lines_are_errors(self):
        self.assertEqual(rc.course_lines([('daemon_stopped', 'ended 3'), ('publish_exit', 'ended 1')]),
                         [('course_daemon_stopped', 'ERROR', 'ended 3'), ('course_publish_exit', 'ERROR', 'ended 1')])
        self.assertEqual(rc.course_lines([]), [])

    def test_read_verdicts(self):
        d = tempfile.mkdtemp(prefix='restore-verdicts-')
        try:
            p = os.path.join(d, 'verdicts.tsv')
            self.assertEqual(rc.read_verdicts(p), [])
            with open(p, 'w') as fh:
                fh.write('daemon_stopped\tskyzfsd serve ended with 3 on SIGTERM\npublish_exit\tended 1\n')
            self.assertEqual(rc.read_verdicts(p), [('daemon_stopped', 'skyzfsd serve ended with 3 on SIGTERM'),
                                                   ('publish_exit', 'ended 1')])
        finally:
            shutil.rmtree(d)

    def test_steps(self):
        got, bad = rc.steps('step resolve 1 2\nfact x y\nstep clone 2 5\n', ('resolve', 'clone'))
        self.assertEqual(bad, [])
        self.assertEqual(rc.times(got), '0.00 s: resolve 0.00, clone 0.00')
        _, bad = rc.steps('step clone 1 2\nstep resolve 2 3\n', ('resolve', 'clone'))
        self.assertTrue(bad)
        _, bad = rc.steps('step resolve 5 2\nstep clone 6 7\n', ('resolve', 'clone'))
        self.assertTrue(bad)
        _, bad = rc.steps('step resolve 1 4\nstep clone 3 7\n', ('resolve', 'clone'))
        self.assertTrue(bad)
        _, bad = rc.steps('step resolve x 2\nstep clone 3 7\n', ('resolve', 'clone'))
        self.assertTrue(bad)

    def test_digest_stays_on_its_file_system(self):
        d = tempfile.mkdtemp(prefix='restore-digest-')
        try:
            os.makedirs(os.path.join(d, 'sub'))
            with open(os.path.join(d, 'sub', 'f'), 'wb') as fh:
                fh.write(b'x')
            os.symlink('sub/f', os.path.join(d, 'link'))
            prev = os.getcwd()
            got = rc.digest_dir(d)
            self.assertEqual(got, {'sub/f': '2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881'})
            self.assertEqual(os.getcwd(), prev)
            with mock.patch.object(rc.hashlib, 'sha256', side_effect=OSError(5, 'Input/output error')):
                with self.assertRaises(OSError):
                    rc.digest_dir(d)
            self.assertEqual(os.getcwd(), prev, 'a failed read leaves the working directory as it was')
        finally:
            shutil.rmtree(d)

    def test_read_t(self):
        files = {'name.txt': T + '\n',
                 't-datasets.tsv': f'{POOL}\tfilesystem\t1001\n{POOL}/a\tfilesystem\t1002\n',
                 't-mountpoints.tsv': f'{POOL}\t/skzcut\tlocal\n{POOL}/a\t/skzcut/a\tinherited from {POOL}\n',
                 't-local.tsv': f'{POOL}\tmountpoint\t/skzcut\n{POOL}/a\tcompression\tlz4\n',
                 't-snapshots.tsv': f'{POOL}@{T}\t1\n{POOL}/a@{T}\t2\n{POOL}@s1\t9\n',
                 't-digest.tsv': f'{POOL}\tr1\th1\n',
                 'later.tsv': 'skz-later\t48\t49\n',
                 't-txg.txt': '40\n',
                 't-status.txt': '\tp\tONLINE\n\t  1\tONLINE\n\tlogs\n\t  900\tONLINE\n'}
        f = rc.read_t(lambda fn: files[fn])
        self.assertEqual((f['t_txg'], f['synced_txg'], f['logs']), (40, 49, ['900']))
        self.assertEqual(f['pool'], POOL)
        self.assertEqual(f['snapguids'], {POOL: 1, POOL + '/a': 2})
        self.assertEqual(f['local'][POOL + '/a'], {'compression': 'lz4'})
        self.assertEqual(f['digest'][POOL + '/a'], {})
        self.assertEqual(f['later_txg'], 48)
        files['name.txt'] = '\n'
        with self.assertRaises(rc.RigError):
            rc.read_t(lambda fn: files[fn])


class MainTests(unittest.TestCase):
    """The check's main() as far as the cut: what the course saw, a cut
    without T and a premise not met are the rig's error, and no restore
    is run after any (no node B is reached)."""

    def setUp(self):
        self.d = tempfile.mkdtemp(prefix='restore-main-')
        self.r = os.path.join(self.d, 'r')
        os.makedirs(self.r)
        files = {'name.txt': T + '\n',
                 't-datasets.tsv': f'{POOL}\tfilesystem\t1001\n',
                 't-mountpoints.tsv': f'{POOL}\t/skzcut\tlocal\n',
                 't-local.tsv': f'{POOL}\tmountpoint\t/skzcut\n',
                 't-snapshots.tsv': f'{POOL}@{T}\t1\n',
                 't-digest.tsv': '',
                 'later.tsv': 'skz-later\t48\t49\n',
                 't-txg.txt': '40\n',
                 't-status.txt': '\tp\tONLINE\n'}
        for fn, text in files.items():
            self.put(fn, text)
        self.saved = (sys.argv, dict(os.environ))
        for k in ('SKZ_NODEB', 'SKZ_S3_ENDPOINT', 'SKZ_S3_BUCKET'):
            os.environ.pop(k, None)

    def tearDown(self):
        sys.argv = self.saved[0]
        os.environ.clear()
        os.environ.update(self.saved[1])
        shutil.rmtree(self.d)

    def put(self, fn, text):
        with open(os.path.join(self.r, fn), 'w') as fh:
            fh.write(text)

    def row(self, group):
        self.put('snaprow.txt', f'ref\tab\t1\nsnaprow\ts\t2\t{group}\tc\tid\t4\th\nmanifest\t4\th\tmatches\n')

    def main(self):
        sys.argv = ['restore_check.py', 'rlater', self.d, '-', '-', '1']
        got = rc.main()
        with open(os.path.join(self.d, 'results.tsv')) as fh:
            lines = {ln.split('\t')[0]: ln.split('\t')[1] for ln in fh if ln.strip()}
        return got, lines

    def test_the_course_verdicts_are_the_rigs_error(self):
        # The lead's ruling on #200: the input the restore's verdict needs
        # not there is exit 2, and it is not dropped.
        self.put('verdicts.tsv', 'daemon_stopped\tskyzfsd serve ended with 3 on SIGTERM\n')
        self.put('snaprow.txt', 'ref\tnone\n')
        got, lines = self.main()
        self.assertEqual(got, 2)
        self.assertEqual(lines['course_daemon_stopped'], 'ERROR')
        self.assertEqual(lines['cut_holds_t'], 'ERROR')
        self.assertNotIn('d_restore_exit', lines)
        self.assertNotIn('rig_error', lines)

    def test_a_cut_without_t_is_the_rigs_error(self):
        self.row(39)
        got, lines = self.main()
        self.assertEqual((got, lines['cut_holds_t']), (2, 'ERROR'))
        self.assertNotIn('premise_later_cut', lines)

    def test_a_premise_not_met_is_the_rigs(self):
        self.row(48)
        got, lines = self.main()
        self.assertEqual((got, lines['cut_holds_t'], lines['premise_later_cut']), (2, 'ok', 'ERROR'))
        self.assertNotIn('rig_error', lines)

    def test_a_premise_met_goes_on_to_node_b(self):
        # With no node B configured, the next step is the rig's error.
        self.row(49)
        got, lines = self.main()
        self.assertEqual((got, lines['premise_later_cut'], lines['rig_error']), (2, 'ok', 'ERROR'))


if __name__ == '__main__':
    unittest.main()
