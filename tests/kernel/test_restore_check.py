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
    commands and keeps what they change."""

    def __init__(self, work, logs=('900',)):
        self.work = work
        self.pool = POOL
        self.guid = '777'
        self.logs = list(logs)
        self.imported = False
        self.readonly = False
        self.mounted = {}
        # name -> {'local': {}, 'snaps': [(snap, guid, content)], 'content': str}
        d = {}

        def add(name, local, snaps):
            d[name] = {'local': dict(local), 'snaps': list(snaps), 'content': 'later:' + name}
        add(POOL, {'mountpoint': '/skzcut', 'compression': 'off', 'skz:tag': 'later'},
            [(T, 1, 't:' + POOL), ('skz-later', 101, 'later')])
        add(POOL + '/a', {'compression': 'off'}, [(T, 2, 't:skzcut/a'), ('skz-later', 102, 'later')])
        add(POOL + '/a/b', {'compression': 'gzip'}, [(T, 3, 't:skzcut/a/b'), ('skz-later', 103, 'later')])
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

    def rename_pool(self, new):
        old = self.pool
        if new == old:
            return
        self.ds = {new + k[len(old):]: v for k, v in self.ds.items()}
        self.holds = {new + k[len(old):]: v for k, v in self.holds.items()}
        self.pool = new

    def snaps(self):
        return [(f'{n}@{s}', g) for n in sorted(self.ds) for s, g, _c in self.ds[n]['snaps']]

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
        return 1, '', f'fake: no {c[0]}'

    def nodeb(self, c):
        if c[1] == 'snap-row':
            out = c[c.index('--out') + 1]
            with open(out, 'wb') as fh:
                fh.write(manifest_bytes(AT_T))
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
        if c[0] == 'reguid':
            self.guid = '888'
            return 0, '', ''
        if c[0] == 'get':
            return 0, self.guid + '\n', ''
        if c[0] == 'export':
            self.imported = False
            self.mounted = {}
            return 0, '', ''
        if c[0] == 'list':
            return (0, self.pool + '\n', '') if self.imported else (1, '', 'no such pool')
        return 1, '', 'fake zpool'

    def zfs(self, c):
        assert self.imported, f'zfs {c} with no pool'
        if c[0] == 'list' and 'snapshot' in c:
            return 0, ''.join(f'{n}\t{g}\n' for n, g in self.snaps()), ''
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
            moved = {k: v for k, v in self.ds.items() if k == src or k.startswith(src + '/')}
            for k in moved:
                del self.ds[k]
                self.ds[dst + k[len(src):]] = moved[k]
            self.holds = {(dst + k[len(src):] if k.split('@')[0] == src or k.startswith(src + '/') else k): v
                          for k, v in self.holds.items()}
            return 0, '', ''
        if c[0] == 'destroy':
            d = c[-1]
            for k in [k for k in self.ds if k == d or k.startswith(d + '/')]:
                for s, _g, _c in self.ds[k]['snaps']:
                    if self.holds.get(f'{k}@{s}'):
                        return 1, '', f'{k}@{s} is held'
                del self.ds[k]
            return 0, '', ''
        if c[0] == 'get' and '-s' in c:
            ds = self.ds[c[-1]]
            alt = '/alt'
            out = ''
            for k, v in sorted(ds['local'].items()):
                out += f'{k}\t{alt + v if k == "mountpoint" else v}\n'
            return 0, out, ''
        if c[0] == 'get':
            n = c[-1]
            return 0, f'mountpoint\t/alt{self.mountpoint(n)}\ntype\tfilesystem\ncanmount\ton\n', ''
        if c[0] == 'set':
            k, v = c[1].split('=', 1)
            self.ds[c[2]]['local'][k] = v
            return 0, '', ''
        if c[0] == 'inherit':
            del self.ds[c[2]]['local'][c[1]]
            return 0, '', ''
        if c[0] == 'rollback':
            n, s = c[-1].split('@')
            snaps = self.ds[n]['snaps']
            i = [x[0] for x in snaps].index(s)
            for later, _g, _c in snaps[i + 1:]:
                if self.holds.get(f'{n}@{later}'):
                    return 1, '', f'{n}@{later} is held'
            self.ds[n]['content'] = snaps[i][2]
            self.ds[n]['snaps'] = snaps[:i + 1]
            return 0, '', ''
        if c[0] == 'mount':
            self.mounted[c[-1]] = self.mountpoint(c[-1])
            return 0, '', ''
        return 1, '', f'fake zfs: {c}'


class StandTests(unittest.TestCase):
    def setUp(self):
        self.work = tempfile.mkdtemp(prefix='restore-test-')
        self.fake = FakeZfs(self.work)
        self.saved = ra.run
        ra.run = self.fake.run
        self.out = []
        self.saved_emit = ra.emit
        ra.emit = self.out.append

    def tearDown(self):
        ra.run = self.saved
        ra.emit = self.saved_emit
        shutil.rmtree(self.work)

    def stand(self, cmd='restore', pool='skzr', skip=(), head=False):
        return ra.Stand({'cmd': cmd, 'nodeb': '/x/skyzfs-nodeb', 'endpoint': 'e', 'bucket': 'b',
                         'volume': 'cut-rlater', 'snapshot': T, 'pool': pool, 'altroot': '/alt',
                         'work': self.work, 'skip': list(skip), 'head': head})

    def steps(self):
        return [ln.split()[1] for ln in self.out if ln.startswith('step ')]

    def test_restore_brings_back_t(self):
        self.stand().restore()
        f = self.fake
        self.assertEqual(sorted(f.ds), sorted('skzr' + m['name'][len(POOL):] for m in AT_T))
        for m in AT_T:
            n = 'skzr' + m['name'][len(POOL):]
            self.assertEqual(f.ds[n]['local'], m['local'], n)
            self.assertEqual(f.ds[n]['content'], 't:' + m['name'], n)
            self.assertEqual([s for s, _g, _c in f.ds[n]['snaps']], [T], n)
        self.assertEqual({k for k, v in f.holds.items() if v}, set())
        self.assertEqual(f.mounted['skzr/m/i'], '/skz-m/i')
        self.assertEqual(f.mounted['skzr'], '/skzcut')
        self.assertEqual(len(f.mounted), len(AT_T))
        self.assertEqual(self.steps(), list(ra.RESTORE_STEPS))
        self.assertIn('fact logs_removed 1 900', self.out)
        self.assertIn('fact pool_guid 777 888', self.out)
        self.assertFalse(f.logs)

    def test_step_lines_are_monotonic(self):
        self.stand().restore()
        got, bad = rc.steps('\n'.join(self.out), ra.RESTORE_STEPS)
        self.assertEqual(bad, [])
        self.assertEqual(len(got), len(ra.RESTORE_STEPS))

    def test_each_skip_leaves_its_mark(self):
        for skip, look in (('rollback', lambda f: f.ds['skzr/a']['content'] == 'later:skzcut/a'),
                           ('destroys', lambda f: 'skzr/new' in f.ds),
                           ('renames', lambda f: 'skzr/r' not in f.ds),
                           ('properties', lambda f: f.ds['skzr/m']['local'] == {'mountpoint': '/skz-m2'})):
            with self.subTest(skip=skip):
                self.fake.__init__(self.work)
                self.out.clear()
                self.stand(skip=[skip]).restore()
                self.assertTrue(look(self.fake), skip)
                self.assertNotIn(skip, self.steps())

    def test_member_missing_is_refused(self):
        del self.fake.ds[POOL + '/new/v']
        with self.assertRaises(ra.Refused):
            self.stand().restore()

    def test_root_t_elsewhere_is_refused(self):
        d = self.fake.ds
        d[POOL]['snaps'][0], d[POOL + '/a']['snaps'][0] = ((T, 2, 'x'), (T, 1, 'y'))
        with self.assertRaises(ra.Refused) as e:
            self.stand().restore()
        self.assertIn('root', str(e.exception))

    def test_members_fact_names_the_moved(self):
        self.stand().restore()
        line = [ln for ln in self.out if ln.startswith('fact members ')][0].split()
        self.assertEqual(line[2:5], ['7', 'moved', '2'])
        self.assertEqual(sorted(line[5:]), ['skzcut/r:skzr/r2', 'skzcut/v:skzr/new/v'])

    def test_other_hold_is_refused(self):
        self.fake.holds[POOL + '@skz-later'].add('person')
        with self.assertRaises(ra.Refused) as e:
            self.stand().restore()
        self.assertIn('person', str(e.exception))

    def test_browse_mounts_each_t_read_only_at_its_place(self):
        self.stand('browse', pool='skzb').browse()
        f = self.fake
        self.assertTrue(f.readonly)
        self.assertEqual(f.guid, '777')
        want = {'skzb@' + T: '/alt/skzcut', 'skzb/a@' + T: '/alt/skzcut/a', 'skzb/a/b@' + T: '/alt/skzcut/a/b',
                'skzb/m@' + T: '/alt/skz-m', 'skzb/m/i@' + T: '/alt/skz-m/i', 'skzb/r2@' + T: '/alt/skzcut/r',
                'skzb/new/v@' + T: '/alt/skzcut/v'}
        self.assertEqual(f.mounted, want)
        self.assertEqual(self.steps(), list(ra.BROWSE_STEPS))
        mount_calls = [c for c in f.calls if c[0] == 'mount']
        self.assertTrue(all(c[c.index('-o') + 1] == 'ro' for c in mount_calls))

    def test_browse_head_mounts_the_live_datasets(self):
        self.stand('browse', pool='skzb', head=True).browse()
        self.assertTrue(all('@' not in s for s in self.fake.mounted))


class PlanTests(unittest.TestCase):
    def test_manifest_parses_and_refuses(self):
        m = ra.parse_manifest(manifest_bytes(AT_T), T)
        self.assertEqual(m['pool'], POOL)
        self.assertEqual(m['pool_guid'], 777)
        self.assertEqual(m['members'][3][4], {'mountpoint': '/skz-m'})
        for bad in (b'nope', manifest_bytes(AT_T, snapshot='other'), manifest_bytes(AT_T[1:]),
                    manifest_bytes(AT_T).replace(b'"version":1', b'"version":2'),
                    manifest_bytes(AT_T).replace(b'skyzfs-manifest', b'other')):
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
            member(POOL + '/z', 12, kind='volume')]), T)
        p = ra.places(m['members'], 'skzcut')
        self.assertEqual(p['skzcut/m/i'], '/skz-m/i')
        self.assertEqual(p['skzcut/a/b'], '/skzcut/a/b')
        self.assertIsNone(p['skzcut/n'])
        self.assertIsNone(p['skzcut/n/k'])
        self.assertIsNone(p['skzcut/o'])
        self.assertEqual(p['skzcut/o/k'], '/skzcut/o/k')
        self.assertIsNone(p['skzcut/z'])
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
        self.assertEqual(ra.log_devices('\tp\tONLINE\n\t  1\tONLINE\n'), [])

    def test_parse_args(self):
        base = ['--nodeb', 'n', '--endpoint', 'e', '--bucket', 'b', '--volume', 'v', '--snapshot', 't',
                '--pool', 'p', '--altroot', '/a', '--work', '/w']
        a = ra.parse(['restore'] + base + ['--skip', 'rollback'])
        self.assertEqual(a['skip'], ['rollback'])
        self.assertTrue(ra.parse(['browse'] + base + ['--head'])['head'])
        self.assertEqual(ra.parse(['clean', '--pool', 'p', '--work', '/w'])['pool'], 'p')
        for bad in (['restore'] + base + ['--skip', 'resolve'], ['browse'] + base + ['--skip', 'rollback'],
                    ['restore'] + base + ['--head'], ['restore'] + base[2:], ['other'], [],
                    ['restore'] + base + ['--pool', 'q']):
            with self.assertRaises(ValueError, msg=bad):
                ra.parse(bad)

    def test_snaprow_parse(self):
        s = ra.parse_snaprow('ref\tab\t1\nsnaprow\tnone\nmanifest\tnone\n')
        self.assertEqual(s['snaprow'], ['none'])
        self.assertEqual(rc.snaprow_group('snaprow\ts\t2\t50\tc\tid\t4\th\n'), 50)
        self.assertIsNone(rc.snaprow_group('snaprow\tnone\n'))


def facts():
    files = {POOL: {'r1': 'h1'}, POOL + '/a': {'a1': 'h2'}, POOL + '/a/b': {'b1': 'h3'},
             POOL + '/m': {'m1': 'h4'}, POOL + '/m/i': {'i1': 'h5'}, POOL + '/r': {'q1': 'h6'},
             POOL + '/v': {'v1': 'h7'}}
    f = {'t': T, 'pool': POOL, 'later_txg': 48}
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
            'digest': {names[n]: dict(f['digest'][n]) for n in f['datasets']}}


def seen_browse(f, pool='skzb', alt='/alt'):
    mounts = [(pool + n[len(POOL):] + '@' + T, rc.under(alt, f['mountpoints'][n][0]), ['ro'])
              for n in f['datasets']]
    return {'readonly': 'on', 'mounts': mounts,
            'guids': {pool + n[len(POOL):] + '@' + T: f['snapguids'][n] for n in f['datasets']},
            'digest': {rc.under(alt, f['mountpoints'][n][0]): dict(f['digest'][n]) for n in f['datasets']}}


class JudgeTests(unittest.TestCase):
    def test_a_good_restore_holds(self):
        f = facts()
        bad = rc.judge_restore(f, seen_restore(f), 'skzr', '/alt')
        self.assertEqual({k: v for k, v in bad.items() if v}, {})
        self.assertEqual(sorted(bad), ['d_restore_content', 'd_restore_holds', 'd_restore_local',
                                       'd_restore_mounts', 'd_restore_names', 'd_restore_snapshots'])

    def test_restore_plants_each_caught(self):
        f = facts()
        plants = {
            'd_restore_names': lambda s: s['datasets'].append('skzr/new'),
            'd_restore_snapshots': lambda s: s['snapshots'].append('skzr@skz-later'),
            'd_restore_holds': lambda s: s['holds'].append(('skzr@' + T, 'skyzfs-publish')),
            'd_restore_local': lambda s: s['local']['skzr/a'].update(compression='off'),
            'd_restore_mounts': lambda s: s['mounts'].__setitem__(3, ('skzr/m', '/alt/skz-m2', ['rw'])),
            'd_restore_content': lambda s: s['digest']['skzr/a/b'].update(b1='other'),
        }
        for line, plant in plants.items():
            with self.subTest(line=line):
                s = seen_restore(f)
                plant(s)
                bad = rc.judge_restore(f, s, 'skzr', '/alt')
                self.assertTrue(bad[line], line)
        s = seen_restore(f)
        s['local']['skzr/r'] = {'skz:new': '1'}
        self.assertTrue(rc.judge_restore(f, s, 'skzr', '/alt')['d_restore_local'])
        s = seen_restore(f)
        s['datasets'].remove('skzr/v')
        self.assertTrue(rc.judge_restore(f, s, 'skzr', '/alt')['d_restore_names'])

    def test_default_root_mountpoint_maps_to_the_pool_name(self):
        f = facts()
        f['mountpoints'] = {n: ('/skzcut' + n[len(POOL):], 'default' if n == POOL else 'inherited from x')
                            for n in f['datasets']}
        self.assertEqual(rc.place_at_t(f, POOL + '/a', 'skzr'), '/skzr/a')
        self.assertEqual(rc.place_at_t(f, POOL + '/a', None), '/skzcut/a')
        f['mountpoints'][POOL] = ('/skzcut', 'local')
        self.assertEqual(rc.place_at_t(f, POOL + '/a', 'skzr'), '/skzcut/a')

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
            got = rc.digest_dir(d)
            self.assertEqual(got, {'sub/f': '2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881'})
            self.assertEqual(os.getcwd(), '/')
        finally:
            shutil.rmtree(d)

    def test_read_t(self):
        files = {'name.txt': T + '\n',
                 't-datasets.tsv': f'{POOL}\tfilesystem\t1001\n{POOL}/a\tfilesystem\t1002\n',
                 't-mountpoints.tsv': f'{POOL}\t/skzcut\tlocal\n{POOL}/a\t/skzcut/a\tinherited from {POOL}\n',
                 't-local.tsv': f'{POOL}\tmountpoint\t/skzcut\n{POOL}/a\tcompression\tlz4\n',
                 't-snapshots.tsv': f'{POOL}@{T}\t1\n{POOL}/a@{T}\t2\n{POOL}@s1\t9\n',
                 't-digest.tsv': f'{POOL}\tr1\th1\n',
                 'later.tsv': 'skz-later\t48\n'}
        f = rc.read_t(lambda fn: files[fn])
        self.assertEqual(f['pool'], POOL)
        self.assertEqual(f['snapguids'], {POOL: 1, POOL + '/a': 2})
        self.assertEqual(f['local'][POOL + '/a'], {'compression': 'lz4'})
        self.assertEqual(f['digest'][POOL + '/a'], {})
        self.assertEqual(f['later_txg'], 48)
        files['name.txt'] = '\n'
        with self.assertRaises(rc.RigError):
            rc.read_t(lambda fn: files[fn])


if __name__ == '__main__':
    unittest.main()
