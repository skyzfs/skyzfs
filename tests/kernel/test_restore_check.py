#!/usr/bin/env python3
"""Tests of the restore rig's check (restore_check.py), with no kernel:
the parsers, the pauses and the driver (against a stand-in agent that
speaks the real one's pause protocol), the judgements of the restore,
the browse and rec_c, the strace readers, and main() on the course's
files."""
import json
import os
import shutil
import sys
import tempfile
import unittest
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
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


class PlanTests(unittest.TestCase):
    def test_manifest_parses_and_refuses(self):
        m = rc.parse_manifest(manifest_bytes(AT_T), T)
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
            with self.assertRaises(rc.Refused):
                rc.parse_manifest(bad, T)

    def test_hex_values(self):
        self.assertEqual(rc.local_value('k', {'encoding': 'hex', 'value': '6361c3a9'}), 'caé')
        with self.assertRaises(rc.Refused):
            rc.local_value('k', {'encoding': 'hex', 'value': 'ff'})
        with self.assertRaises(rc.Refused):
            rc.local_value('k', 5)

    def test_mapped(self):
        self.assertEqual(rc.pool_mapped('skzcut', 'skzcut', 'skzr'), 'skzr')
        self.assertEqual(rc.pool_mapped('skzcut/a/b', 'skzcut', 'skzr'), 'skzr/a/b')
        with self.assertRaises(rc.Refused):
            rc.pool_mapped('skzcutx/a', 'skzcut', 'skzr')

    def test_local_as_restored(self):
        self.assertEqual(rc.local_as_restored({'canmount': 'on', 'quota': '0', 'a': '1'}, {'a': '1'}),
                         ({'a': '1'}, ['canmount=on', 'quota=0']))
        # Only what T lacks, and only on and none.
        self.assertEqual(rc.local_as_restored({'canmount': 'on'}, {'canmount': 'noauto'})[0], {'canmount': 'on'})
        self.assertEqual(rc.local_as_restored({'canmount': 'noauto'}, {})[0], {'canmount': 'noauto'})
        self.assertEqual(rc.local_as_restored({'quota': '9'}, {})[0], {'quota': '9'})
        self.assertEqual(rc.local_as_restored({'refquota': 'none'}, {'refquota': '5'})[0], {'refquota': 'none'})

    def test_zfs_counts_are_left_out(self):
        # Run 47405615872: ZFS added its counts to datasets renamed or
        # made under a count limit, on node A after T as in the restore.
        self.assertEqual(rc.settable({'filesystem_count': '1', 'snapshot_count': '2', 'quota': '5'}), {'quota': '5'})
        self.assertEqual(rc.settable({'filesystem_limit': '8'}), {'filesystem_limit': '8'})
        f = {'datasets': {POOL: ('filesystem', 1), POOL + '/a': ('filesystem', 2)}, 'pool': POOL,
             'local': {POOL: {}, POOL + '/a': {'snapshot_count': '1'}}}
        seen = {'local': {'skzr/a': {'filesystem_count': '1', 'snapshot_count': '2', 'compression': 'lz4'}}}
        self.assertEqual(rc.zfs_counts(f, seen, 'skzr'),
                         ['skzr/a: filesystem_count=1 snapshot_count=2 (at T snapshot_count=1)'])
        self.assertEqual(rc.zfs_counts(f, {'local': {}}, 'skzr'), ['skzr/a: none (at T snapshot_count=1)'])

    def test_mount_fact(self):
        self.assertEqual(rc.mount_fact('fact mounted 7 by_canmount 5 explicit 2\n'),
                         '7 mounted: 5 by setting canmount, 2 with zfs mount')
        self.assertIn('did not reach', rc.mount_fact('fact mounted 7\n'))

    def test_strip_altroot(self):
        self.assertEqual(rc.strip_altroot('/alt/skz-m', '/alt'), '/skz-m')
        self.assertEqual(rc.strip_altroot('/alt', '/alt/'), '/')
        self.assertEqual(rc.strip_altroot('/altx/a', '/alt'), '/altx/a')
        self.assertEqual(rc.strip_altroot('none', '/alt'), 'none')

    def test_log_devices(self):
        text = ('  pool: p\nconfig:\n\n\tNAME\t\tSTATE\n\tp\t\tONLINE\n\t  111\t\tONLINE\n'
                '\tlogs\t\n\t  222\t\tUNAVAIL\n\t  333\t\tONLINE\n\t    444\tONLINE\n'
                '\tcache\n\t  555\tONLINE\n\nerrors: No known data errors\n')
        self.assertEqual(rc.log_devices(text), ['222', '333'])
        mirror = ('\tp\tONLINE\n\t  111\tONLINE\n\tlogs\n\t  mirror-1\tONLINE\n\t    444\tONLINE\n'
                  '\t    445\tONLINE\n')
        self.assertEqual(rc.log_devices(mirror), ['mirror-1'])
        self.assertEqual(rc.log_devices('\tp\tONLINE\n\t  1\tONLINE\n'), [])

    def test_snaprow_parse(self):
        s = rc.parse_snaprow('ref\tab\t1\nsnaprow\tnone\nmanifest\tnone\n')
        self.assertEqual(s['snaprow'], ['none'])
        self.assertEqual(rc.snaprow_group('snaprow\ts\t2\t50\tc\tid\t4\th\n'), 50)
        self.assertIsNone(rc.snaprow_group('snaprow\tnone\n'))
        self.assertIsNone(rc.snaprow_group('snaprow\ts\t2\tx\tc\tid\t4\th\n'))

    def test_a_place_outside_the_altroot_is_refused(self):
        with self.assertRaises(rc.Refused):
            rc.under('/alt', '/../etc')
        self.assertEqual(rc.under('/alt/', '/skz-m/./i'), '/alt/skz-m/i')
        self.assertEqual(rc.under('/alt', '/'), '/alt')
        for rel in ('skz-m', '', './x'):
            with self.subTest(place=rel), self.assertRaises(rc.Refused):
                rc.under('/alt', rel)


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
    f['received'] = {POOL + '/v': {'quota': '536870912', 'snapshot_limit': '18446744073709551615'}}
    return f


def seen_restore(f, pool='skzr', alt='/alt'):
    names = {n: pool + n[len(POOL):] for n in f['datasets']}
    return {'datasets': sorted(names.values()),
            'snapshots': sorted(x + '@' + T for x in names.values()),
            'holds': [],
            'local': {names[n]: dict(v) for n, v in f['local'].items() if v},
            'received': {names[n]: dict(v) for n, v in f['received'].items()},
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
                                       'd_restore_log', 'd_restore_mounts', 'd_restore_names', 'd_restore_received',
                                       'd_restore_snapshots'])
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
            'd_restore_received': lambda s: s['received']['skzr/v'].pop('snapshot_limit'),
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
        # ZFS's own counts are left out; a count limit is not.
        s = seen_restore(f)
        s['local']['skzr/a'].update(filesystem_count='1', snapshot_count='2')
        self.assertEqual(rc.judge_restore(f, s, 'skzr', '/alt')[0]['d_restore_local'], [])
        s['local']['skzr/a'].update(filesystem_limit='none')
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
        # canmount at T as zfs get reads it (t-canmount.tsv), received
        # included, over the local one (coding's case on #230: rcvoff).
        f['local'][POOL + '/a'] = {}
        f['canmount'] = {POOL + '/a': 'off'}
        self.assertIsNone(rc.place_at_t(f, POOL + '/a', 'skzr'))
        f['canmount'] = {POOL + '/a': 'on'}
        self.assertEqual(rc.place_at_t(f, POOL + '/a', 'skzr'), '/skzcut/a')

    def test_seen_restore_reads_local_and_received(self):
        # What the restore left, as zfs gets it: local and received, each
        # with -p, a mountpoint under the altroot as stored.
        def fake(cmd, timeout=600):
            if cmd[:2] == ['zfs', 'get'] and '-s' in cmd:
                src = cmd[cmd.index('-s') + 1]
                return 0, {'local': 'skzr\tmountpoint\t/alt/skzcut\n',
                           'received': 'skzr/v\tsnapshot_limit\t18446744073709551615\n'
                                       'skzr/rcv\tmountpoint\t/alt/skz-rcv\n'}[src], ''
            if cmd[:2] == ['zpool', 'status']:
                return 0, '\tskzr\tONLINE\n', ''
            return 0, '', ''
        with mock.patch.object(rc, 'bounded', side_effect=fake), \
                mock.patch.object(rc, 'zfs_mounts', return_value=[]):
            s = rc.seen_restore('skzr', '/alt')
        self.assertEqual(s['local'], {'skzr': {'mountpoint': '/skzcut'}})
        self.assertEqual(s['received'], {'skzr/v': {'snapshot_limit': '18446744073709551615'},
                                         'skzr/rcv': {'mountpoint': '/skz-rcv'}})

    def test_received_values_in_force_as_at_t(self):
        # rcvn (#230): its received snapshot_limit=none in force after the
        # restore, not a local 7 and not a plain zfs inherit's default;
        # rcvx: the stream's mount point, received but not in force at T,
        # is not brought into force.
        f = facts()
        s = seen_restore(f)
        self.assertEqual(rc.judge_restore(f, s, 'skzr', '/alt')[0]['d_restore_received'], [])
        s['received']['skzr/v'].pop('snapshot_limit')
        self.assertEqual(rc.judge_restore(f, s, 'skzr', '/alt')[0]['d_restore_received'],
                         ["skzr/v: [('quota', '536870912')], at T [('quota', '536870912'), "
                          "('snapshot_limit', '18446744073709551615')]"])
        s = seen_restore(f)
        s['received']['skzr/a'] = {'mountpoint': '/skz-rcvx'}
        self.assertEqual(rc.judge_restore(f, s, 'skzr', '/alt')[0]['d_restore_received'],
                         ["skzr/a: [('mountpoint', '/skz-rcvx')], at T []"])

    def test_a_received_canmount_off_is_not_mounted(self):
        # rcvoff: its canmount=off received, so not in t-local.tsv; mounted
        # by the restore or browsed, it is caught.
        f = facts()
        f['canmount'] = {n: 'on' for n in f['datasets']}
        f['canmount'][POOL + '/v'] = 'off'
        s = seen_restore(f)
        self.assertEqual(rc.judge_restore(f, s, 'skzr', '/alt')[0]['d_restore_mounts'],
                         ['skzr/v mounted at /alt/skzcut/v, at T nowhere'])
        s['mounts'] = [m for m in s['mounts'] if m[0] != 'skzr/v']
        bad, said = rc.judge_restore(f, s, 'skzr', '/alt')
        self.assertFalse(any(bad.values()), bad)
        self.assertEqual(said, '6 of the 6 members with a place compared')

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
        m = rc.parse_manifest(manifest_bytes(AT_T), T)
        self.assertEqual(rc.manifest_members(f, m), [])
        f['snapguids'][POOL + '/a'] = 99
        f['local'][POOL + '/m'] = {}
        bad = rc.manifest_members(f, m)
        self.assertEqual(len(bad), 2)
        # Node A's read-only counts are no property a manifest carries
        # (run 47407633034); one in the manifest is still a difference.
        f = facts()
        f['local'][POOL + '/m'].update(filesystem_count='0', snapshot_count='1')
        self.assertEqual(rc.manifest_members(f, m), [])
        m2 = rc.parse_manifest(manifest_bytes(AT_T), T)
        m2['members'][0][4]['snapshot_count'] = '1'
        self.assertEqual(len(rc.manifest_members(facts(), m2)), 1)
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
        # Every line is judged (the review of #200, L1): the early line
        # beside a control's own is a line too many, and alone it is
        # ctl_early's and ctl_unguarded's catch.
        self.assertEqual(rc.judge_control('ctl_rollback', 0, '', dict(judged, d_restore_early=['x'])),
                         ('FAILED', 'caught by d_restore_content d_restore_early d_restore_local d_restore_received '
                          'd_restore_snapshots, EXPECTED d_restore_content d_restore_local d_restore_received '
                          'd_restore_snapshots'))
        early = dict({k: [] for k in judged}, d_restore_early=['x'])
        for key in ('ctl_early', 'ctl_unguarded'):
            with self.subTest(control=key):
                self.assertEqual(rc.judge_control(key, 0, '', early), ('CAUGHT', 'by d_restore_early'))
                self.assertEqual(rc.judge_control(key, 0, '', dict(early, d_restore_early=[]))[0], 'FAILED')
                self.assertEqual(rc.judge_control(key, 0, '', dict(early, d_restore_local=['x']))[0], 'FAILED')
        self.assertFalse(hasattr(rc, 'EARLY_CONTROLS'))
        # The pauses not as asked are the rig's error, before the lines.
        self.assertEqual(rc.judge_control('ctl_rollback', 0, '', judged, ['2 paused, 1 resumed']),
                         ('ERROR', 'the control\'s pauses do not hold: 2 paused, 1 resumed'))
        self.assertEqual(rc.judge_control('ctl_rollback', 0, '', judged, [])[0], 'CAUGHT')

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
                 't-canmount.tsv': f'{POOL}\ton\n{POOL}/a\toff\n',
                 't-received.tsv': f'{POOL}/a\tquota\t0\n{POOL}/a\tmountpoint\t/x\n',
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
        self.assertEqual(f['canmount'], {POOL: 'on', POOL + '/a': 'off'})
        self.assertEqual(f['received'], {POOL + '/a': {'quota': '0', 'mountpoint': '/x'}})
        self.assertEqual(rc.read_t(lambda fn: dict(files, **{'t-received.tsv': ''})[fn])['received'], {})
        with self.assertRaises(rc.RigError):
            rc.read_t(lambda fn: dict(files, **{'t-canmount.tsv': ''})[fn])
        files['name.txt'] = '\n'
        with self.assertRaises(rc.RigError):
            rc.read_t(lambda fn: files[fn])


# The facts the members and rollback steps say when they ran (restore/run.rs).
STEP_FACTS = 'fact space_none 0\nfact space_set 0\nfact limits_returned 0\n'


def generic_out(nset=0, ninh=0, points=None, nspace=None):
    """A restore's stdout as the agent prints it, paused at each point;
    `fact space_set NSPACE` where NSPACE is given."""
    pts = list(points if points is not None else rc.RESTORE_POINTS)
    out = []
    for p in pts:
        out += [f'paused {p}', f'resumed {p}']
    out.append(f'fact properties set {nset} inherited {ninh}')
    if nspace is not None:
        out += ['fact rolled_back 2', f'fact space_set {nspace}']
    return '\n'.join(out) + '\n'


def looks_for(out, mounts=()):
    pts = [ln[len('paused '):] for ln in out.splitlines() if ln.startswith('paused ')]
    return [{'t': i, 'i': i + 1, 'point': p, 'mounts': [list(m) for m in mounts]} for i, p in enumerate(pts)] + \
        [{'t': 99, 'i': len(pts) + 1, 'point': 'end', 'mounts': [list(m) for m in mounts]}]


class PauseTests(unittest.TestCase):
    def test_pause_points(self):
        got = rc.pause_points(POOL, 'skzr', [POOL, POOL + '/a', 'other/x', POOL + 'x'], ['mountpoint', 'quota'])
        self.assertEqual(got[:len(rc.RESTORE_POINTS)], list(rc.RESTORE_POINTS))
        dss = ('skzr', 'skzr/a', 'skzr/skz-restore-1')
        self.assertEqual(got[len(rc.RESTORE_POINTS):],
                         [f'{w}:{k}:{ds}' for k in ('mountpoint', 'quota') for ds in dss for w in ('set', 'inherit')]
                         + [f'space:{k}:{ds}' for k in rc.LIMITS for ds in dss])
        self.assertEqual(rc.pause_points(POOL, 'skzr', [], ['quota']), list(rc.RESTORE_POINTS))
        # The count limits too (run 47405615872: the agent reached two
        # set: and two space: points of rcv's count limits, never asked).
        for p in ('space:filesystem_limit:skzr/a', 'space:snapshot_limit:skzr'):
            self.assertIn(p, got)
        self.assertIn('set:snapshot_limit:skzr/a', rc.pause_points(POOL, 'skzr', [POOL, POOL + '/a'], rc.POINT_KEYS))

    def test_aside_names(self):
        # One a member but the root; one more for each name of that form,
        # which the agent's plan skips.
        self.assertEqual(rc.aside_names('skzr', []), [])
        self.assertEqual(rc.aside_names('skzr', ['skzr']), [])
        self.assertEqual(rc.aside_names('skzr', ['skzr', 'skzr/a', 'skzr/a/b']),
                         ['skzr/skz-restore-1', 'skzr/skz-restore-2'])
        self.assertEqual(rc.aside_names('skzr', ['skzr', 'skzr/a', 'skzr/skz-restore-1']),
                         [f'skzr/skz-restore-{k}' for k in (1, 2, 3)])
        self.assertEqual(rc.aside_names('skzr', ['skzr/a']), ['skzr/skz-restore-1'])

    def test_pause_points_reach_the_names_aside(self):
        # With the renames skipped the properties and rollback steps act
        # on the members aside (run 47364285279's ctl_renames).
        got = rc.pause_points(POOL, 'skzr', [POOL] + [f'{POOL}/{n}' for n in 'abcdef'], ['quota'])
        for k in range(1, 7):
            for p in ('set:quota', 'inherit:quota', 'space:reservation'):
                self.assertIn(f'{p}:skzr/skz-restore-{k}', got)

    def test_points_of(self):
        d = tempfile.mkdtemp(prefix='restore-points-')
        try:
            files = {'t-datasets.tsv': f'{POOL}\tfilesystem\t1\n{POOL}/a\tfilesystem\t2\n',
                     't-local.tsv': f'{POOL}/a\tskz:tag\tx\n',
                     'now-datasets.txt': f'{POOL}\n{POOL}/a\n{POOL}/new\n',
                     'now-local.tsv': f'{POOL}/new\trecordsize\t8192\n'}
            for fn, text in files.items():
                with open(os.path.join(d, fn), 'w') as fh:
                    fh.write(text)
            got = rc.points_of(d, 'skzr')
            sets = sorted(p for p in got if p.startswith('set:'))
            keys = sorted(set(rc.POINT_KEYS) | {'skz:tag', 'recordsize'})
            dss = ('skzr', 'skzr/a', 'skzr/new', 'skzr/skz-restore-1', 'skzr/skz-restore-2')
            self.assertEqual(sets, sorted(f'set:{k}:{ds}' for k in keys for ds in dss))
            spaces = sorted(p for p in got if p.startswith('space:'))
            self.assertEqual(spaces, sorted(f'space:{k}:{ds}' for k in rc.LIMITS for ds in dss))
            self.assertEqual(len(got), len(rc.RESTORE_POINTS) + 2 * len(sets) + len(spaces))
            with open(os.path.join(d, 't-datasets.tsv'), 'w'):
                pass
            with self.assertRaises(rc.RigError):
                rc.points_of(d, 'skzr')
        finally:
            shutil.rmtree(d)

    def test_pause_premise_holds(self):
        # The properties step's looks come before its own generic look.
        out = generic_out(1, 1, list(rc.RESTORE_POINTS[:7]) + ['set:quota:skzr/a', 'inherit:canmount:skzr']
                          + list(rc.RESTORE_POINTS[7:]))
        self.assertEqual(rc.pause_premise(out, looks_for(out)), [])

    def test_pause_premise_counts_each_steps_looks_against_its_own_fact(self):
        # Agent 238b932: the members step sets each space limit to none,
        # with a set: look each, and says `fact space_none N`; the
        # properties step's set count drops by as many.
        rp = list(rc.RESTORE_POINTS)
        members = ['set:quota:skzr/a', 'set:reservation:skzr/m']
        pts = rp[:3] + members + rp[3:7] + ['set:compression:skzr/a'] + rp[7:]
        out = generic_out(1, 0, pts) + 'fact space_none 2\n'
        self.assertEqual(rc.pause_premise(out, looks_for(out)), [])
        cases = {
            'no space_none fact': (generic_out(1, 0, pts), 'members step'),
            'space_none says one': (generic_out(1, 0, pts) + 'fact space_none 1\n', 'members step'),
            'the members set: counted as the properties step\'s': (
                generic_out(3, 0, pts) + 'fact space_none 0\n', 'members step'),
            'a set: in the aside step': (
                generic_out(1, 0, rp[:4] + ['set:quota:skzr/a'] + rp[4:7] + ['set:compression:skzr/a'] + rp[7:])
                + 'fact space_none 0\n', 'aside step'),
            'an inherit: in the members step': (
                generic_out(0, 1, rp[:3] + ['inherit:quota:skzr/a'] + rp[3:]), 'members step'),
            'a space: in the properties step': (
                generic_out(0, 0, rp[:7] + ['space:quota:skzr/a'] + rp[7:], nspace=1), 'properties step'),
            'a set: after the last look': (generic_out(1, 0, rp + ['set:quota:skzr/a']), 'after the last'),
        }
        for why, (o, word) in cases.items():
            with self.subTest(why=why):
                got = rc.pause_premise(o, looks_for(o))
                self.assertTrue(any(word in b for b in got), (why, got))

    def test_pause_premise_counts_returned_limits_with_the_set_ones(self):
        # Agent a808d58 (R1): a received limit returned with zfs inherit
        # -S pauses at space:K:DS like a set one, and says `fact
        # limits_returned N` after `fact space_set N`.
        rp = list(rc.RESTORE_POINTS)
        space = ['space:quota:skzr/a', 'space:quota:skzr/rcv']
        pts = rp[:8] + space + rp[8:]
        out = generic_out(points=pts, nspace=1) + 'fact limits_returned 1\n'
        self.assertEqual(rc.pause_premise(out, looks_for(out)), [])
        for why, o in {'no limits_returned fact': generic_out(points=pts, nspace=1),
                       'limits_returned says two': generic_out(points=pts, nspace=1) + 'fact limits_returned 2\n',
                       'one returned, no pause for it': generic_out(points=rp[:8] + space[:1] + rp[8:], nspace=1)
                       + 'fact limits_returned 1\n'}.items():
            with self.subTest(why=why):
                got = rc.pause_premise(o, looks_for(o))
                self.assertTrue(any('rollback step' in b and 'space_set + limits_returned' in b for b in got),
                                (why, got))

    def test_pause_premise_requires_the_fact_of_a_step_that_ran(self):
        # #232's review: a step that ran, with no pause in it and no fact,
        # counted 0 and passed.
        rp = list(rc.RESTORE_POINTS)
        stepped = ''.join(f'step {n} {i} {i}\n' for i, n in enumerate(rc.RESTORE_STEPS))
        out = generic_out(points=rp) + stepped + STEP_FACTS
        self.assertEqual(rc.pause_premise(out, looks_for(out)), [])
        for fact, step in (('space_none', 'members'), ('space_set', 'rollback'), ('limits_returned', 'rollback'),
                           ('properties', 'properties')):
            with self.subTest(fact=fact):
                o = ''.join(ln + '\n' for ln in out.splitlines() if not ln.startswith(f'fact {fact} '))
                self.assertIn(f'the {step} step ran and the agent did not say fact {fact}',
                              rc.pause_premise(o, looks_for(o)))
        skipped = ''.join(f'step {n} {i} {i}\n' for i, n in enumerate(rc.RESTORE_STEPS) if n != 'rollback')
        o = generic_out(points=rp) + skipped + 'fact space_none 0\n'
        self.assertEqual([b for b in rc.pause_premise(o, looks_for(o)) if 'did not say' in b], [])

    def test_agent_facts(self):
        out = ('fact limits_received 2\nfact free_wait 120\nfact free_wait 3400\n'
               'fact places_received 1 rcv\nfact limits_returnedx 9\nfact canmount_received 1 rcvoff:off\n')
        self.assertEqual(rc.agent_facts(out, rc.R1_FACTS),
                         'limits_received 2; free_wait 3400; no limits_returned; places_received 1 rcv; '
                         'no places_differ; canmount_received 1 rcvoff:off')
        self.assertEqual(rc.agent_facts('fact places_differ 1 ' + 'x' * 200, ('places_differ',)),
                         ('places_differ 1 ' + 'x' * 200)[:120])

    def test_rcv_cases_line(self):
        good = (f'{POOL}/rcvx\tmountpoint\t/skzcut/rcvx\t/skz-rcvx\tinherited from {POOL}\n'
                f'{POOL}/rcvx\tcanmount\ton\t-\tdefault\n'
                f'{POOL}/rcvoff\tmountpoint\t/skz-rcvoff\t/skz-rcvoff\treceived\n'
                f'{POOL}/rcvoff\tcanmount\toff\toff\treceived\n'
                f'{POOL}/rcvn\tsnapshot_limit\tnone\tnone\treceived\n')
        self.assertEqual(rc.rcv_cases_line(good),
                         ('info_rcv_cases', 'INFO',
                          f'rcvx mountpoint=/skzcut/rcvx (received /skz-rcvx, inherited from {POOL}); '
                          'rcvx canmount=on (received -, default); '
                          'rcvoff mountpoint=/skz-rcvoff (received /skz-rcvoff, received); '
                          'rcvoff canmount=off (received off, received); '
                          'rcvn snapshot_limit=none (received none, received)'))
        for short in (good.split('\n', 1)[1], good.replace('\treceived\n', '\n')):
            with self.assertRaises(rc.RigError):
                rc.rcv_cases_line(short)

    def test_count_limits_line(self):
        both = 'mountpoint\treceived\nquota\treceived\nfilesystem_limit\treceived\nsnapshot_limit\treceived\n'
        key, v, d = rc.count_limits_line(both)
        self.assertEqual((key, v), ('info_count_limits', 'INFO'))
        self.assertIn('returns 2 received count limit(s)', d)
        none = both.replace('limit\treceived', 'limit\tlocal')
        self.assertIn('carried no count limit', rc.count_limits_line(none)[2])
        one = both.replace('snapshot_limit\treceived', 'snapshot_limit\tdefault')
        self.assertIn('returns 1 received', rc.count_limits_line(one)[2])
        with self.assertRaises(rc.RigError):
            rc.count_limits_line('mountpoint\treceived\nfilesystem_limit\treceived\n')

    def test_fact_numbers(self):
        out = 'fact properties set 3 inherited 1\nfact space_none 2\nfact space_none x\nfact space_set 4 5\n'
        self.assertEqual(rc.fact_numbers(out, 'properties', ['set', None, 'inherited', None]), [3, 1])
        self.assertEqual(rc.fact_numbers(out, 'space_none', [None]), [2])
        self.assertIsNone(rc.fact_numbers(out, 'space_set', [None]))
        self.assertIsNone(rc.fact_numbers(out, 'properties', ['inherited', None, 'set', None]))
        self.assertIsNone(rc.fact_numbers('', 'space_none', [None]))

    def test_pause_premise_counts_space_points_against_the_rollback_fact(self):
        space = ['space:quota:skzr/a', 'space:reservation:skzr/a']
        pts = list(rc.RESTORE_POINTS[:8]) + space + [rc.RESTORE_POINTS[8]]
        out = generic_out(points=pts, nspace=2)
        self.assertEqual(rc.pause_premise(out, looks_for(out)), [])
        cases = {
            'fewer space: than the fact': generic_out(points=pts[:-2] + pts[-1:], nspace=2),
            'more space: than the fact': generic_out(points=pts, nspace=1),
            'space: with no fact': generic_out(points=pts),
            'none paused, the fact says one': generic_out(nspace=1),
        }
        for why, o in cases.items():
            with self.subTest(why=why):
                got = rc.pause_premise(o, looks_for(o))
                self.assertTrue(any('space:' in b for b in got), (why, got))
        # The rollback step skipped or none set: no space: points.
        out = generic_out(nspace=0)
        self.assertEqual(rc.pause_premise(out, looks_for(out)), [])

    def test_pause_premise_both_ways(self):
        cases = {
            'a look not paused': generic_out(points=rc.RESTORE_POINTS[1:]),
            'looks out of order': generic_out(points=('log', 'import') + rc.RESTORE_POINTS[2:]),
            'a point not asked': generic_out(points=rc.RESTORE_POINTS + ('mount',)),
            'fewer set: than the fact': generic_out(nset=1),
            'more inherit: than the fact': generic_out(points=rc.RESTORE_POINTS + ('inherit:quota:skzr',)),
        }
        for why, out in cases.items():
            with self.subTest(why=why):
                self.assertTrue(rc.pause_premise(out, looks_for(out)), why)
        out = generic_out()
        self.assertTrue(rc.pause_premise(out.replace('resumed rollback\n', ''), looks_for(out)), 'not resumed')
        self.assertTrue(rc.pause_premise(out, looks_for(out)[1:]), 'a look missing')
        self.assertEqual(rc.pause_premise(out, looks_for(out)), [])
        # No properties fact (the step skipped): no set: and no inherit:.
        bare = '\n'.join(ln for ln in out.splitlines() if not ln.startswith('fact'))
        self.assertEqual(rc.pause_premise(bare, looks_for(bare)), [])

    def test_early_from_looks(self):
        rows = [('skzr/m', '/alt/skz-m', 'zfs', ['rw']), ('skzcut/m', '/skz-m', 'zfs', ['rw']),
                ('skzrx', '/alt/x', 'zfs', ['rw'])]
        out = generic_out()
        looks = looks_for(out)
        self.assertEqual(rc.early_from_looks(looks, 'skzr'), [])
        looks[3]['mounts'] = [list(r) for r in rows]
        self.assertEqual(rc.early_from_looks(looks, 'skzr'), ['skzr/m at /alt/skz-m (at members)'])
        # The end is after the mount step: not early.
        looks = looks_for(out)
        looks[-1]['mounts'] = [list(r) for r in rows]
        self.assertEqual(rc.early_from_looks(looks, 'skzr'), [])
        self.assertEqual(rc.read_looks('{"point": "end", "mounts": []}\n\n'), [{'point': 'end', 'mounts': []}])

    def test_mount_rows(self):
        text = 'skzr/a /alt/a\\040b zfs rw,xattr 0 0\nshort line\n'
        self.assertEqual(rc.mount_rows(text), [('skzr/a', '/alt/a b', 'zfs', ['rw', 'xattr'])])
        self.assertTrue(rc.of_pool('skzr@x', 'skzr') and rc.of_pool('skzr/a', 'skzr') and rc.of_pool('skzr', 'skzr'))
        self.assertFalse(rc.of_pool('skzrx', 'skzr'))


# A stand-in for the agent's pause protocol: prints `paused P` for each
# point of --pause-at, waits for the pause file, removes it, prints
# `resumed P`, and ends with the status its first argument names. With
# `hang` it never ends.
FAKE = r'''
import os, sys, time
a = sys.argv[1:]
code = a[0]
pts = a[a.index('--pause-at') + 1].split(',') if '--pause-at' in a else []
pf = a[a.index('--pause-file') + 1] if '--pause-file' in a else None
for p in pts:
    print('paused ' + p, flush=True)
    end = time.monotonic() + 10
    while not os.path.exists(pf):
        if time.monotonic() > end:
            print('fact never resumed ' + p, flush=True)
            sys.exit(9)
        time.sleep(0.01)
    os.unlink(pf)
    print('resumed ' + p, flush=True)
print('args ' + ' '.join(a[1:]), flush=True)
if code == 'hang':
    time.sleep(60)
sys.exit(int(code) if code != 'hang' else 0)
'''


class PlainAgentTests(unittest.TestCase):
    """plain_agent and Node.args (M4.5f10-rigs): --plain where the agent's
    help names it, nothing for an agent from before M4.5f9."""

    def setUp(self):
        self.d = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.d)
        rc._PLAIN_AGENT.clear()
        self.addCleanup(rc._PLAIN_AGENT.clear)

    def agent(self, name, help_text):
        p = os.path.join(self.d, name)
        with open(p, 'w') as f:
            f.write('#!/bin/sh\necho "$1" >> "$0.calls"\n'
                    f'[ "$1" = help ] && printf "%s\\n" "{help_text}"\nexit 0\n')
        os.chmod(p, 0o755)
        return p

    def test_an_agent_that_offers_it_is_given_plain_once(self):
        a = self.agent('new', '  KEY: (--passphrase-file PATH) [--slot N], or --plain')
        self.assertEqual(rc.plain_agent(a), ['--plain'])
        self.assertEqual(rc.plain_agent(a), ['--plain'])
        with open(a + '.calls') as f:
            self.assertEqual(f.read(), 'help\n')

    def test_an_older_agent_or_none_is_given_nothing(self):
        self.assertEqual(rc.plain_agent(self.agent('old', 'skyzfs-agent restore --endpoint URL')), [])
        self.assertEqual(rc.plain_agent(os.path.join(self.d, 'missing')), [])

    def test_the_command_line_ends_with_the_choice(self):
        a = self.agent('new', 'or --plain')
        node = mock.Mock(e={'CUT_AGENT': a, 'SKZ_S3_ENDPOINT': 'e', 'SKZ_S3_BUCKET': 'b', 'CUT_LAUNCHER': 'l',
                            'CUT_REGUID': 'r', 'CUT_CLONE_SKYZFSD': 's'}, work=self.d)
        node.name = 'n'
        args = rc.Node.args(node, 'restore', 'x', 'p', 't', 'alt', 'w')
        self.assertEqual(args[:2], [a, 'restore'])
        self.assertEqual(args[-1], '--plain')
        self.assertEqual(rc.restore_kill.option(args, '--source'), 'cut-n')


class DriveTests(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp(prefix='restore-drive-')
        self.fake = os.path.join(self.d, 'fake.py')
        with open(self.fake, 'w') as fh:
            fh.write(FAKE)
        self.n = 0

    def tearDown(self):
        shutil.rmtree(self.d)

    def look(self):
        self.n += 1
        return {'t': self.n, 'mounts': [['skzr/m', '/alt/m', 'zfs', ['rw']]] if self.n == 2 else []}

    def text(self, fn):
        with open(os.path.join(self.d, fn)) as fh:
            return fh.read()

    def test_paused_at_each_point_and_looked_at(self):
        got = rc.drive(self.d, 'restore', ['import', 'set:quota:skzr'], [sys.executable, '-I', self.fake, '3'],
                       look=self.look)
        self.assertEqual(got, 3)
        self.assertEqual(self.text('restore.rc'), '3\n')
        out = self.text('restore.out')
        self.assertIn('paused import\nresumed import\npaused set:quota:skzr\nresumed set:quota:skzr\n', out)
        self.assertIn('--pause-file ' + os.path.join(self.d, 'restore.pause'), out)
        looks = rc.read_looks(self.text('restore-looks.jsonl'))
        self.assertEqual([(lk['i'], lk['point']) for lk in looks], [(1, 'import'), (2, 'set:quota:skzr'), (3, 'end')])
        self.assertEqual(looks[1]['mounts'], [['skzr/m', '/alt/m', 'zfs', ['rw']]])
        self.assertEqual(rc.early_from_looks(looks, 'skzr'), ['skzr/m at /alt/m (at set:quota:skzr)'])
        self.assertFalse(os.path.exists(os.path.join(self.d, 'restore.pause')))

    def test_no_points_no_pause_option(self):
        self.assertEqual(rc.drive(self.d, 'browse', [], [sys.executable, '-I', self.fake, '0'], look=self.look), 0)
        self.assertNotIn('--pause-at', self.text('browse.out'))
        self.assertEqual([lk['point'] for lk in rc.read_looks(self.text('browse-looks.jsonl'))], ['end'])

    def test_a_run_past_the_limit_is_cut(self):
        got = rc.drive(self.d, 'restore', ['import'], [sys.executable, '-I', self.fake, 'hang'], limit=2,
                       look=self.look)
        self.assertEqual(got, 'timeout')
        self.assertEqual(self.text('restore.rc'), 'timeout\n')
        self.assertEqual(rc.main(['restore_check.py', 'drive', self.d, 'x', os.devnull, 'plain', '--',
                                  sys.executable, '-I', self.fake, '0']), 0)


def cap(label, status=None, mounts=None, wops=25.0, writer=(10, 20), events='', status_rc='0', events_rc='0'):
    return {'label': label, 'status': STATUS if status is None else status, 'status_rc': status_rc,
            'mounts': rc.mount_rows(MOUNTS_A if mounts is None else mounts),
            'iostat': (f'skzcut\t1\t2\t0\t{wops}\t0\t0\n/dev/loop0\t1\t2\t0\t3\t0\t0\n'
                       f'/dev/loop1\t-\t-\t0\t{wops}\t0\t0\n'),
            'events': events, 'events_rc': events_rc, 'writer': list(writer) if writer else None}


STATUS = '''  pool: skzcut
 state: ONLINE
config:

\tNAME        STATE     READ WRITE CKSUM
\tskzcut      ONLINE       0     0     0
\t  /dev/loop0  ONLINE     0     0     0
\tlogs
\t  /dev/loop1  ONLINE     0     0     0

errors: No known data errors
'''
MOUNTS_A = 'skzcut /skzcut zfs rw 0 0\nskzcut/m /skz-m zfs rw 0 0\nskzcut/w /skzcut/w zfs rw 0 0\n' \
    'skzcut@skz-1 /skzcut/.zfs/snapshot/skz-1 zfs ro 0 0\n'
NODE_A = {'pool': 'skzcut', 'guid': 4660, 'paths': ['/dev/loop0', '/dev/loop1', '/w/rlog.img'],
          'devs': ['7,0', '7,1'], 'log': '/dev/loop1'}


def ev(eid, cls='sysevent.fs.zfs.config_sync', pool='skzcut', guid=0x1234):
    return (f'Dec  4 2026 10:00:00.000000000 {cls}\n\tclass = "{cls}"\n\tpool = "{pool}"\n'
            f'\tpool_guid = {guid:#x}\n\teid = {eid:#x}\n\n')


def evs(*recs):
    return 'TIME                           CLASS\n' + ''.join(recs)


class RecCTests(unittest.TestCase):
    def test_read_node_a(self):
        text = 'pool\tskzcut\t-\nguid\t4660\t-\ndata\t/dev/loop0\t7,0\nlog\t/dev/loop1\t7,1\nlogfile\t/w/rlog.img\t-\n'
        self.assertEqual(rc.read_node_a(text), NODE_A)
        for drop in ('guid', 'log\t'):
            with self.subTest(without=drop), self.assertRaises(rc.RigError):
                rc.read_node_a(''.join(ln + '\n' for ln in text.splitlines() if not ln.startswith(drop)))
        with self.assertRaises(rc.RigError):
            rc.read_node_a(text.replace('4660', 'x'))

    def test_capture(self):
        d = tempfile.mkdtemp(prefix='restore-cap-')
        try:
            files = {'c-status-m0.txt': STATUS, 'c-status-m0.txt.rc': '0\n', 'c-mounts-m0.txt': MOUNTS_A,
                     'c-iostat-m0.txt': '', 'c-events-m0.txt': evs(ev(1)), 'c-events-m0.txt.rc': '0\n',
                     'c-writer-m0.txt': '10\n20\n'}
            for fn, text in files.items():
                with open(os.path.join(d, fn), 'w') as fh:
                    fh.write(text)
            c = rc.capture(d, 'm0')
            self.assertEqual((c['status_rc'], c['writer'], len(c['mounts'])), ('0', [10, 20], 4))
            with open(os.path.join(d, 'c-writer-m0.txt'), 'w') as fh:
                fh.write('10\n')
            self.assertIsNone(rc.capture(d, 'm0')['writer'])
            os.unlink(os.path.join(d, 'c-events-m0.txt.rc'))
            with self.assertRaises(rc.RigError):
                rc.capture(d, 'm0')
        finally:
            shutil.rmtree(d)

    def test_judge_c_holds(self):
        b = cap('x-b', events=evs(ev(1)))
        a = cap('x-a', events=evs(ev(1), ev(2)))
        judged, why = rc.judge_c(b, a, NODE_A)
        self.assertEqual((judged, why), ({k: [] for k in rc.C_SUBS}, []))

    def test_judge_c_each_sub(self):
        offline = STATUS.replace('/dev/loop1  ONLINE ', '/dev/loop1  OFFLINE')
        plants = {
            'rec_c_online': dict(status=offline),
            'rec_c_events': dict(events=evs(ev(1), ev(2, 'sysevent.fs.zfs.vdev_online'))),
            'rec_c_mounts': dict(mounts=MOUNTS_A.replace('skzcut/m /skz-m', 'skzcut/m /skz-m2')),
            'rec_c_target': dict(mounts=MOUNTS_A + 'skz-ctl /skz-m tmpfs rw 0 0\n'),
            'rec_c_writer': dict(wops=0.0),
        }
        for sub, kw in plants.items():
            with self.subTest(sub=sub):
                kw.setdefault('events', evs(ev(1)))
                judged, why = rc.judge_c(cap('x-b', events=evs(ev(1))), cap('x-a', **kw), NODE_A)
                self.assertEqual(why, [])
                self.assertEqual([k for k, v in judged.items() if v],
                                 sorted({sub, 'rec_c_mounts'} if sub == 'rec_c_mounts' else {sub}))
        # Another pool's event, a clone's mount of its own, the writer's
        # count still: the first two are not node A's, the third is.
        judged = rc.judge_c(cap('x-b', events=evs(ev(1))),
                            cap('x-a', events=evs(ev(1), ev(2, 'ereport.fs.zfs.io', 'skzr', 7)),
                                mounts=MOUNTS_A + 'skzr/m /alt/skz-m zfs rw 0 0\n'), NODE_A)[0]
        self.assertEqual([k for k, v in judged.items() if v], [])
        judged = rc.judge_c(cap('x-b', events=evs(ev(1))), cap('x-a', events=evs(ev(1)), writer=(20, 20)), NODE_A)[0]
        self.assertEqual([k for k, v in judged.items() if v], ['rec_c_writer'])
        # A failed status is no status.
        judged = rc.judge_c(cap('x-b', events=evs(ev(1))), cap('x-a', events=evs(ev(1)), status_rc='124'), NODE_A)[0]
        self.assertEqual([k for k, v in judged.items() if v], ['rec_c_online'])

    def test_judge_c_window_not_whole(self):
        _j, why = rc.judge_c(cap('x-b', events=evs(ev(1))), cap('x-a', events=evs(ev(1), ev(3))), NODE_A)
        self.assertTrue(why)
        _j, why = rc.judge_c(cap('x-b', events=evs(ev(1)), events_rc='124'), cap('x-a', events=evs(ev(1))), NODE_A)
        self.assertTrue(why)

    def test_judge_c_control_both_ways(self):
        for key, want in rc.C_EXPECTED.items():
            with self.subTest(control=key):
                judged = {k: (['x'] if k in want else []) for k in rc.C_SUBS}
                self.assertEqual(rc.judge_c_control(key, judged, []), ('CAUGHT', 'by ' + ' '.join(sorted(want))))
                self.assertEqual(rc.judge_c_control(key, {k: [] for k in rc.C_SUBS}, []),
                                 ('FAILED', 'not caught: no line differs'))
                other = next(k for k in rc.C_SUBS if k not in want)
                self.assertEqual(rc.judge_c_control(key, dict(judged, **{other: ['y']}), [])[0], 'FAILED')
                fewer = dict(judged, **{sorted(want)[0]: []})
                self.assertEqual(rc.judge_c_control(key, fewer, [])[0], 'FAILED')
                self.assertEqual(rc.judge_c_control(key, judged, ['gap'])[0], 'ERROR')
        self.assertEqual(sorted(rc.C_EXPECTED), ['ctl_c_events', 'ctl_c_mounts', 'ctl_c_online', 'ctl_c_target',
                                                 'ctl_c_writer'])

    def main_window(self, look=None, **plant):
        """rec_c_lines' verdicts; PLANT: {capture: cap()'s arguments}."""
        args = {'m0': dict(events=evs(ev(1))), 'm1': dict(events=evs(ev(1), ev(2))),
                'm2': dict(events=evs(ev(2), ev(3)), writer=(30, 40))}
        for lbl, kw in plant.items():
            args[lbl] = dict(args[lbl], **kw)
        looks = [{'i': 1, 'point': 'import', 'mounts': rc.mount_rows(MOUNTS_A if look is None else look)},
                 {'i': 2, 'point': 'end', 'mounts': rc.mount_rows(MOUNTS_A)}]
        caps = [cap(lbl, **args[lbl]) for lbl in ('m0', 'm1', 'm2')]
        lines = rc.rec_c_lines(caps, [('restore', looks), ('browse', [])], NODE_A)
        return {k: v for k, v, _d in lines}

    def test_rec_c_lines_hold(self):
        self.assertEqual(self.main_window(), dict({k: 'ok' for k in rc.C_SUBS}, premise_c_node_a='ok'))

    def test_rec_c_lines_each_sub(self):
        offline = STATUS.replace('/dev/loop1  ONLINE ', '/dev/loop1  OFFLINE')
        plants = {
            'rec_c_online': dict(m2=dict(status=offline)),
            'rec_c_events': dict(m2=dict(events=evs(ev(2), ev(3), ev(4, 'resource.fs.zfs.statechange')))),
            'rec_c_mounts': dict(look=MOUNTS_A.replace('skzcut/w /skzcut/w zfs rw 0 0\n', '')),
            'rec_c_target': dict(look=MOUNTS_A + 'skzr/w /skzcut/w zfs rw 0 0\n'),
            'rec_c_writer': dict(m1=dict(writer=(20, 20))),
        }
        for sub, kw in plants.items():
            with self.subTest(sub=sub):
                got = self.main_window(**kw)
                self.assertEqual({k: v for k, v in got.items() if v != 'ok'}, {sub: 'FAILED'})
        # The writer's count over the whole window, not only over each 3 s.
        got = self.main_window(m2=dict(writer=(5, 6)))
        self.assertEqual({k: v for k, v in got.items() if v != 'ok'}, {'rec_c_writer': 'FAILED'})
        # m0's event gone from the queue's tail by m2 is not new, and m1's
        # last gone too leaves the window not known whole (window()).
        got = self.main_window(m2=dict(events=evs(ev(2), ev(3), ev(4))))
        self.assertEqual({k: v for k, v in got.items() if v != 'ok'}, {})
        got = self.main_window(m2=dict(events=evs(ev(3), ev(4))))
        self.assertEqual({k: v for k, v in got.items() if v != 'ok'}, {'rec_c_events': 'ERROR'})
        # A window not known whole is the rig's error, and a verdict wins.
        got = self.main_window(m2=dict(events=evs(ev(2), ev(3), ev(5))))
        self.assertEqual({k: v for k, v in got.items() if v != 'ok'}, {'rec_c_events': 'ERROR'})
        got = self.main_window(m2=dict(events=evs(ev(2), ev(3), ev(5, 'ereport.fs.zfs.io'))))
        self.assertEqual({k: v for k, v in got.items() if v != 'ok'}, {'rec_c_events': 'FAILED'})

    def test_rec_c_premise(self):
        for kw in (dict(m0=dict(wops=0.0)), dict(m0=dict(status_rc='124'))):
            with self.subTest(plant=kw):
                got = self.main_window(**kw)
                self.assertEqual(got, dict({k: 'ERROR' for k in rc.C_SUBS}, premise_c_node_a='ERROR'))


CLONE_OPEN = 'openat(AT_FDCWD, "/dev/clone", O_RDWR|O_EXCL|O_DIRECT) = 4</dev/clone<block 259:3>>'


def trace_of(tool_lines, agent_lines=('openat(AT_FDCWD, "/dev/loop1", O_RDONLY) = -1 EACCES (Permission denied)',)):
    """{tid: text} of an strace -ff --pidns-translation of the agent's
    tree, as the real one is: the agent (100) spawns the launcher (101),
    which opens node A's device before its exec (not the tool's) and
    forks 102, PID 1 of a PID namespace of its own; 102 execs /reguid and
    spawns a thread, 2 in its namespace and 103 in strace's, which opens
    the clone (libzpool's I/O threads)."""
    return {100: '\n'.join(list(agent_lines) + ['execve("/usr/bin/skyzfs-agent", ["skyzfs-agent"], 0x1) = 0',
                                                'clone3({flags=0}, 88) = 101', 'exit_group(0) = ?']),
            101: '\n'.join(['execve("/usr/bin/skyzfs-reguid-launch", ["l"], 0x1) = 0',
                            'openat(AT_FDCWD, "/dev/loop0", O_RDONLY) = 3</dev/loop0<block 7:0>>',
                            'clone3({flags=CLONE_NEWPID|CLONE_NEWNS, exit_signal=SIGCHLD}, 88) = 102']),
            102: '\n'.join(['execve("/reguid", ["/reguid", "run"], 0x2) = 0',
                            'clone3({flags=CLONE_VM|CLONE_THREAD}, 88) = 2 /* 103 in strace\'s PID NS */']
                           + list(tool_lines)),
            103: CLONE_OPEN}


class StraceTests(unittest.TestCase):
    def test_tool_tree(self):
        root, tree = rc.tool_tree(trace_of([]))
        self.assertEqual((root, sorted(tree)), (102, [102, 103]))
        self.assertNotIn('execve', tree[102], 'from the exec on')
        self.assertEqual(rc.tool_tree({1: 'x'}), (None, {}))

    def test_strace_translates_pids(self):
        self.assertEqual(rc.STRACE, ['strace', '-I1', '-f', '-ff', '-yy', '--pidns-translation'])

    def test_tool_tree_pidns(self):
        """A thread the tool spawned is followed by the tid strace names
        its file by, not the one its namespace returned (#232's review,
        B1), at any depth."""
        t = trace_of(['clone3({flags=CLONE_VM}, 88) = 3 /* 104 in strace\'s PID NS */'])
        t[103] += '\nclone3({flags=CLONE_VM}, 88) = 4 /* 105 in strace\'s PID NS */'
        t[104] = 'read(5, "", 1) = 0'
        t[105] = 'read(5, "", 1) = 0'
        t[2] = t[3] = t[4] = 'openat(AT_FDCWD, "/dev/loop0", O_RDONLY) = 3</dev/loop0<block 7:0>>'
        self.assertEqual(sorted(rc.tool_tree(t)[1]), [102, 103, 104, 105])

    def test_tool_line_premises(self):
        """ERROR where strace did not follow a thread, followed one no
        read line made, or the tree holds no open of the clone."""
        t = trace_of(['clone3({flags=CLONE_VM}, 88) = 3 /* 104 in strace\'s PID NS */'])
        v, d = rc.tool_line(t, NODE_A, 'restore')
        self.assertEqual(v, 'ERROR')
        self.assertIn('1 with no file of their own (104)', d)
        t = trace_of([])
        t[106] = 'read(5, "", 1) = 0'
        v, d = rc.tool_line(t, NODE_A, 'restore')
        self.assertEqual(v, 'ERROR')
        self.assertIn('2 files that no clone or fork made (100 106)', d)
        t = trace_of([])
        t[103] = 'openat(AT_FDCWD, "/dev/clone", O_RDWR) = -1 EBUSY (Device or resource busy)'
        v, d = rc.tool_line(t, NODE_A, 'restore')
        self.assertEqual((v, d), ('ERROR', 'restore: the tool\'s 2 threads hold no open of /dev/clone: not the '
                                           'tree that did the tool\'s I/O'))
        # Without the translation the spawn names the namespace's tid: the
        # tool's thread is not found (the fault of 053f702).
        t = trace_of([])
        t[102] = t[102].replace(' /* 103 in strace\'s PID NS */', '')
        self.assertEqual(rc.tool_line(t, NODE_A, 'restore')[0], 'ERROR')

    def test_tool_line_both_ways(self):
        self.assertEqual(rc.tool_line(trace_of([]), NODE_A, 'restore'),
                         ('ok', 'restore: the tool\'s 2 threads opened none of node A\'s devices'))
        self.assertNotIn('loop0', rc.tool_line(trace_of([]), NODE_A, 'restore')[1],
                         'the launcher\'s open before the exec is not the tool\'s')
        plants = ['openat(AT_FDCWD, "/dev/loop1", O_RDONLY) = 5</dev/loop1<block 7:1>>',
                  'read(6</x<block 7:0>>, "", 4096) = 0',
                  'stat("/w/rlog.img", 0x1) = 0']
        for p in plants:
            with self.subTest(plant=p):
                self.assertEqual(rc.tool_line(trace_of([p]), NODE_A, 'restore')[0], 'FAILED')
        t = trace_of([])
        t[103] += '\nopenat(AT_FDCWD, "/dev/loop0", O_RDONLY) = 4</dev/loop0<block 7:0>>'
        self.assertEqual(rc.tool_line(t, NODE_A, 'browse')[0], 'FAILED', 'a thread the tool spawned')
        t = trace_of([])
        t[101] += '\nclone3({flags=0}, 88) = 104'
        t[104] = t[102]
        v, d = rc.tool_line(t, NODE_A, 'browse')
        self.assertEqual(v, 'ERROR', 'two execs: which is the tool not known')
        self.assertIn('2 execve("/reguid")', d)
        self.assertEqual(rc.tool_line({}, NODE_A, 'browse')[0], 'ERROR')

    def test_tool_line_an_open_found_outranks_a_premise(self):
        """An open of node A's device that the trace shows is FAILED even
        where a premise did not hold, which is named beside it (#232's
        second look)."""
        t = trace_of(['clone3({flags=CLONE_VM}, 88) = 3 /* 104 in strace\'s PID NS */',
                      'openat(AT_FDCWD, "/dev/loop1", O_RDONLY) = 5</dev/loop1<block 7:1>>'])
        v, d = rc.tool_line(t, NODE_A, 'restore')
        self.assertEqual(v, 'FAILED')
        self.assertIn('/dev/loop1', d)
        self.assertIn('(and strace did not follow the agent\'s tree', d)
        t = trace_of(['openat(AT_FDCWD, "/dev/loop1", O_RDONLY) = 5</dev/loop1<block 7:1>>'])
        t[103] = 'read(5, "", 1) = 0'
        v, d = rc.tool_line(t, NODE_A, 'restore')
        self.assertEqual(v, 'FAILED')
        self.assertIn('hold no open of /dev/clone', d)

    def test_line_worst(self):
        """rec_c_tool over the two runs: a failure outranks a run that
        could not be judged (#232's third look)."""
        self.assertEqual(rc.line_worst(['ok', 'ok']), 'ok')
        self.assertEqual(rc.line_worst(['ok', 'ERROR']), 'ERROR')
        self.assertEqual(rc.line_worst(['ERROR', 'FAILED']), 'FAILED')
        self.assertEqual(rc.line_worst(['FAILED', 'ERROR']), 'FAILED')
        self.assertEqual(rc.line_worst(['ok', 'NA']), 'ERROR', 'only ok counts as ok')
        self.assertEqual(rc.line_worst([]), 'ERROR')

    def test_main_takes_both_runs_through_the_two_functions(self):
        """main's rec_c_tool and ctl_c_tool are line_worst and
        control_worst over the two runs, not an expression of their own
        (#232's third look)."""
        with open(rc.__file__) as fh:
            src = fh.read()
        self.assertEqual(src.count("('rec_c_tool', line_worst([v for v, _d in tool])"), 1)
        self.assertEqual(src.count("('ctl_c_tool', control_worst([v for v, _d in ctl])"), 1)
        self.assertNotIn("any(v == 'FAILED' for v, _d in", src)

    def test_control_worst(self):
        """A miss outranks a control that could not be made (#232's second
        look)."""
        self.assertEqual(rc.control_worst(['CAUGHT', 'CAUGHT']), 'CAUGHT')
        self.assertEqual(rc.control_worst(['CAUGHT', 'ERROR']), 'ERROR')
        self.assertEqual(rc.control_worst(['ERROR', 'FAILED']), 'FAILED')
        self.assertEqual(rc.control_worst(['FAILED', 'ERROR']), 'FAILED')
        self.assertEqual(rc.control_worst([]), 'ERROR')

    def test_opens_by_program(self):
        t = trace_of(['openat(AT_FDCWD, "/w/rlog.img", O_RDONLY) = 7</w/rlog.img>'])
        t[100] = 'openat(AT_FDCWD, "/dev/loop1", O_RDONLY) = 3</dev/loop1<block 7:1>>\n' + t[100]
        t[104] = 'openat(AT_FDCWD, "/dev/sda", O_RDONLY) = 3</dev/sda<block 7:1>>'
        t[100] += '\nvfork() = 104'
        t[103] += '\nopenat(AT_FDCWD, "/dev/loop0", O_RDONLY) = 5</dev/loop0<block 7:0>>'
        self.assertEqual(rc.opens_by_program(t, NODE_A),
                         {'?': 1, 'skyzfs-reguid-launch': 1, 'reguid': 2, 'skyzfs-agent': 1},
                         'the tool\'s thread through the PID namespace is the tool\'s')

    def test_tool_control(self):
        """ctl_c_tool: an open of node A's device planted in a thread the
        tool spawned is caught; with the judge that reads the first
        thread alone (053f702's) it is not."""
        self.assertEqual(rc.tool_control(trace_of([]), NODE_A, 'restore'),
                         ('CAUGHT', 'restore: an open of /dev/loop0 planted in thread 103 of 2'))
        with mock.patch.object(rc, 'tool_tree', lambda texts: (102, {102: texts[102].split('\n', 1)[1]})):
            self.assertEqual(rc.tool_control(trace_of([]), NODE_A, 'restore')[0], 'ERROR',
                             'with the first thread alone there is no thread to plant in')
        with mock.patch.object(rc, 'named', lambda tree, paths: []), \
                mock.patch.object(rc, 'fd_devices', lambda tree: {}):
            self.assertEqual(rc.tool_control(trace_of([]), NODE_A, 'restore')[0], 'FAILED')
        bad = trace_of(['openat(AT_FDCWD, "/dev/loop0", O_RDONLY) = 4</dev/loop0<block 7:0>>'])
        self.assertEqual(rc.tool_control(bad, NODE_A, 'restore'),
                         ('ERROR', 'restore: not made: the run\'s own rec_c_tool is FAILED'))
        t = trace_of([])
        t[102] += '\n' + CLONE_OPEN
        t[103] = 'read(5, "", 1) = 0'
        self.assertEqual(rc.tool_control(t, NODE_A, 'restore')[0], 'ERROR', 'only the first thread opened it')


class LinesTests(unittest.TestCase):
    """restore_lines and browse_lines on what a run left."""

    def restore_run(self, **kw):
        out = ''.join(f'step {s} {i * 10} {i * 10 + 5}\n' for i, s in enumerate(rc.RESTORE_STEPS))
        out += 'fact logs_removed 1 900\nfact mounted_early 0\n' + generic_out() + STEP_FACTS
        r = {'rc': 0, 'out': out, 'err': '', 'looks': looks_for(out), 'seen': seen_restore(facts()),
             'manifest': manifest_bytes(AT_T)}
        r['seen']['alt'] = '/alt'
        r.update(kw)
        return {k: v for k, v, _d in rc.restore_lines(facts(), r, 'skzr')}, r

    def test_restore_lines(self):
        got, r = self.restore_run()
        self.assertEqual({k: v for k, v in got.items() if v not in ('ok', 'INFO')}, {})
        self.assertEqual(got['premise_pause_points'], 'ok')
        self.assertEqual(got['rec_a_restore'], 'INFO')
        early = looks_for(r['out'], [('skzr/m', '/alt/skz-m', 'zfs', ['rw'])])
        got, _r = self.restore_run(looks=early)
        self.assertEqual({k: v for k, v in got.items() if v not in ('ok', 'INFO')}, {'d_restore_early': 'FAILED'})
        got, _r = self.restore_run(looks=early[1:])
        self.assertEqual(got['premise_pause_points'], 'ERROR')
        got, _r = self.restore_run(rc=1, err='boom')
        self.assertEqual((got['d_restore_exit'], got['premise_pause_points']), ('FAILED', 'INFO'))
        got, _r = self.restore_run(manifest=None)
        self.assertEqual(got['manifest_members'], 'ERROR')
        got, _r = self.restore_run(manifest=b'{}')
        self.assertEqual(got['manifest_members'], 'ERROR')
        with self.assertRaises(rc.RigError):
            self.restore_run(seen=None)

    def test_a_pool_not_imported_leaves_its_lines_not_judged(self):
        # Run 47355491306: a restore refused before its import left
        # d_restore_early, holds, local, mounts and content "ok" (0 of the 0
        # members compared). Each is NA; what is missing still fails.
        empty = {'alt': '/alt', 'datasets': [], 'snapshots': [], 'holds': [], 'local': {}, 'received': {},
                 'mounts': [], 'digest': {}, 'logs': []}
        got, _r = self.restore_run(rc=5, err='refused', out='step resolve 0 5\nstep clone 5 9\n', looks=[],
                                   seen=empty)
        self.assertEqual({k: v for k, v in got.items() if k.startswith('d_restore_') and v == 'NA'},
                         {k: 'NA' for k in ('d_restore_early', 'd_restore_holds', 'd_restore_local',
                                            'd_restore_received', 'd_restore_mounts', 'd_restore_content')})
        self.assertEqual({k: got[k] for k in ('d_restore_exit', 'd_restore_names', 'd_restore_snapshots',
                                              'd_restore_log')}, dict.fromkeys(('d_restore_exit', 'd_restore_names',
                                                                                'd_restore_snapshots', 'd_restore_log'),
                                                                               'FAILED'))
        self.assertNotIn('ok', [v for k, v in got.items() if k.startswith('d_restore_')])
        # Imported, the same lines are judged as before.
        got, _r = self.restore_run()
        self.assertNotIn('NA', got.values())

    def test_browse_lines(self):
        out = ''.join(f'step {s} {i * 10} {i * 10 + 5}\n' for i, s in enumerate(rc.BROWSE_STEPS))
        out += 'fact logs_removed 1 900\n'
        r = {'rc': 0, 'out': out, 'err': '', 'looks': [], 'seen': dict(seen_browse(facts()), alt='/alt')}
        got = {k: v for k, v, _d in rc.browse_lines(facts(), r, 'skzb')}
        self.assertEqual({k: v for k, v in got.items() if v not in ('ok', 'INFO')}, {})
        got = {k: v for k, v, _d in rc.browse_lines(facts(), dict(r, rc=5), 'skzb')}
        self.assertEqual(got['d_browse_exit'], 'FAILED')
        # A browse that imported nothing (run 47355491306): live and
        # content are not judged, readonly and mounts fail.
        gone = {'alt': '/alt', 'readonly': 'not imported', 'mounts': [], 'guids': {}, 'digest': {}}
        got = {k: v for k, v, _d in rc.browse_lines(facts(), dict(r, rc=5, seen=gone), 'skzb')}
        self.assertEqual({k: got[k] for k in ('d_browse_exit', 'd_browse_readonly', 'd_browse_live',
                                              'd_browse_mounts', 'd_browse_content')},
                         {'d_browse_exit': 'FAILED', 'd_browse_readonly': 'FAILED', 'd_browse_live': 'NA',
                          'd_browse_mounts': 'FAILED', 'd_browse_content': 'NA'})

    def test_run_files(self):
        d = tempfile.mkdtemp(prefix='restore-files-')
        try:
            with self.assertRaises(rc.RigError):
                rc.run_files(d, 'restore')
            for fn, text in (('restore.rc', 'timeout\n'), ('restore.out', 'x\n'), ('restore.err', '')):
                with open(os.path.join(d, fn), 'w') as fh:
                    fh.write(text)
            r = rc.run_files(d, 'restore')
            self.assertEqual((r['rc'], r['looks'], r['seen'], r['manifest']), ('timeout', [], None, None))
        finally:
            shutil.rmtree(d)


CASE_E = {'esc': {'t': 'skz-T2', 'mnt': '/skzcut', 'host': '/w/esc-host', 'nodea': 'skzcut'},
          'dd': {'t': 'skz-T3', 'mnt': '/skzcut', 'host': '/w/dd-host', 'nodea': 'skzcut'},
          'nl': {'t': 'skz-T4', 'mnt': '/skzcut', 'host': '/w/nl-host', 'nodea': 'skzcut'},
          'hd': {'t': 'skz-T5', 'mnt': '/skzcut', 'host': '/w/dd-host', 'nodea': 'skzcut'}}
POOLS = {'restore-esc': 'skze', 'browse-esc': 'skzf', 'restore-dd': 'skzg', 'browse-dd': 'skzj',
         'restore-nl': 'skzi', 'head-hd': 'skzh'}
DOTTED = {'dd': ('dd/c', '/dd/l/../m'), 'nl': ('nl/c', '/nl/l/nologin/../../x')}


def case_run(case, label):
    """The run LABEL of CASE as it should be: [pool, label, rc, err, seen,
    host-LABEL.tsv, out], the altroot as given unlike its real path."""
    pool = POOLS[label]
    kind = label.split('-')[0]
    alt, real = f'/r/alts/{label}', f'/real/alts/{label}'
    at = '@' + CASE_E[case]['t'] if kind == 'browse' else ''
    if case == 'esc':
        names = (('', ''), ('/ein', '/ein'), ('/esc', '/esc'), ('/ein/c', '/ein/real'))
    elif case == 'hd':
        names = (('', ''), ('/dd', '/dd'), ('/dd/c', '/dd/m'))
    else:
        names = ()
    mounts = [[f'{pool}{n}{at}', f'{real}/skzcut{p}', ['rw']] for n, p in names]
    err, out, code = '', '', 1
    if case in DOTTED:
        member, place = DOTTED[case]
        code, out = 5, 'step resolve 1 2\nstep clone 2 3\n'
        words = (f'skzcut/{member}: the place "/skzcut{place}" has a ".." component, and zfs mount makes each '
                 'prefix of it a directory before it resolves the dots (design §5.4)')
        if kind == 'restore':
            words = rc.DOTS_RESTORE + words
        err = f'skyzfs-agent: refused: {words}\nskyzfs-agent: To clean up after a restore that did not end done: ...\n'
    elif kind == 'head':
        code = 0
        # As run 47493926371 wrote them.
        out = ('fact browse_unplaced skzcut/hf/c error:_cannot_resolve_/r/skzcut/hf/c:_/r/skzcut/hf/c:_'
               'not_a_directory\n'
               'fact browse_unplaced skzcut/hl/c error:_cannot_resolve_/r/skzcut/hl/c:_/r/skzcut/hl/nowhere:_'
               'a_dangling_symbolic_link:_No_such_file_or_directory_(os_error_2)\nfact mounted 3\n')
    else:
        member, place, to = (('esc/b', '/esc/b', '/w/esc-host') if case == 'esc'
                             else ('dd/c', '/dd/l/../m', '/w/dd-host/m'))
        who = f'{pool}/{member}' if kind == 'restore' else f'skzcut/{member}'
        err = (f'skyzfs-agent: error: {who}: its mount point {alt}/skzcut{place} is {to} with its links followed, '
               f'not under the altroot {real}; it was not mounted, nor anything after it in the order')
        if kind == 'restore':
            err += (f'; mounted before it: {" ".join(m[0] for m in mounts)}; '
                    'the members after it in the order were not mounted (canmount=off)')
        err += (f'\nskyzfs-agent: what the {kind} made is undone: the pool exported, the clone\'s server stopped, '
                f'/w/ra-{label} emptied and the clone deleted in object storage\n')
        # As run 47503315221 wrote them: the undo unmounts what mounted, deepest first, and exports.
        out = (''.join(f'undo unmount {src} {mp}\n' for src, mp, _o in sorted(mounts, key=lambda m: -len(m[1])))
               + f'undo export {pool}\nundo serve 1 9\nundo work 1 vol\nundo clone deleted\nundo record\n')
        mounts = []
    seen = {'alt': alt, 'mounts': mounts}
    if kind == 'restore':
        seen.update(datasets=[] if case == 'esc' else [pool], snapshots=[], holds=[], local={}, received={},
                    digest={}, logs=[])
    else:
        seen.update(readonly='not imported' if case == 'esc' else 'on', guids={}, digest={})
    host = f'alt\t{real}\n' + ('entry\tsub\n' if case != 'esc' else '')
    return [pool, label, code, err, seen, host, out]


def put_cases(put, plant=None):
    """Every case's files as the course writes them; PLANT(label, run)
    may change a run (case_run's list)."""
    for case, runs in rc.CASE_RUNS.items():
        put(f'{case}.tsv', ''.join(f'{k}\t{v}\n' for k, v in CASE_E[case].items()))
        for _key, _kind, label, _pool in runs:
            r = case_run(case, label)
            if plant:
                plant(label, r)
            _p, _l, code, err, seen, host, out = r
            put(f'{label}.rc', f'{code}\n')
            put(f'{label}.out', out)
            put(f'{label}.err', err)
            put(f'seen-{label}.json', json.dumps(seen))
            put(f'host-{label}.tsv', host)


def mounts_plant(f):
    return lambda r: r[4].__setitem__('mounts', f(r[4]['mounts']))


def unmounts_plant(f):
    """F changes the run's undo unmount lines, as [[source, place]]."""
    def plant(r):
        lines = r[6].splitlines()
        un = [ln.split()[2:] for ln in lines if ln.startswith('undo unmount ')]
        rest = [ln for ln in lines if not ln.startswith('undo unmount ')]
        r[6] = ''.join(f'undo unmount {s} {p}\n' for s, p in f(un)) + ''.join(ln + '\n' for ln in rest)
    return plant


def err_plant(old, new):
    return lambda r: r.__setitem__(3, r[3].replace(old, new))


class CaseTests(unittest.TestCase):
    """The cases after the controls: esc/b beneath an absolute link out of
    the altroot, ein/c beneath a relative link inside (snap/T2); dd/c
    whose .. comes after an absolute link out (T3); nl/c whose .. come
    after a missing component under a link out (T4); and the heads' hf/c
    and hl/c whose places are a file and a dangling link (T5)."""

    def judge(self, case, label, plant=None):
        r = case_run(case, label)
        if plant:
            plant(r)
        pool, _label, code, err, seen, host, out = r
        run = {'rc': code, 'err': err, 'seen': seen, 'out': out}
        if label == 'head-hd':
            return rc.head_judge(CASE_E[case], run, rc.read_host(host), pool)
        if case in DOTTED:
            return rc.dots_judge(case, label.split('-')[0], CASE_E[case], run, rc.read_host(host), pool)
        return rc.refusal_judge(case, label.split('-')[0], CASE_E[case], run, rc.read_host(host), pool)

    RUNS = (('esc', 'restore-esc'), ('esc', 'browse-esc'))
    DOTS = (('dd', 'restore-dd'), ('dd', 'browse-dd'), ('nl', 'restore-nl'))

    def test_as_they_should_be(self):
        for case, label in self.RUNS + self.DOTS + (('hd', 'head-hd'),):
            self.assertEqual(self.judge(case, label), [], label)

    def test_each_fault_of_a_refusal_of_dots_is_caught(self):
        faults = {
            'exit 1': lambda r: r.__setitem__(2, 1),
            'exit 0': lambda r: r.__setitem__(2, 0),
            'no words': lambda r: r.__setitem__(3, 'skyzfs-agent: refused: cannot mount\n'),
            'words twice': lambda r: r.__setitem__(3, r[3] + r[3]),
            'the clone\'s name': err_plant(': skzcut/', ': skzg/'),
            'the dots tidied': lambda r: r.__setitem__(3, r[3].replace('/l/../m', '/m')
                                                       .replace('/nologin/../../x', '/x')),
            'a "." component': err_plant('has a ".." component', 'has a "." component'),
            'a member after it': lambda r: r.__setitem__(3, r[3].replace(
                '(design §5.4)\n', '(design §5.4), skzcut/q: the place "/q/.." has a ".." component\n', 1)),
            'a mount': mounts_plant(lambda m: m + [['skzg', '/real/alts/x/skzcut', ['rw']]]),
            'a mount on the host': mounts_plant(lambda m: m + [['skz-a', '/w/dd-host/m', ['rw']],
                                                                ['skz-b', '/w/nl-host/x', ['rw']]]),
            'an entry made in the host': lambda r: r.__setitem__(5, r[5] + 'entry\tnologin\n'),
            'the host\'s sub gone': lambda r: r.__setitem__(5, r[5].replace('entry\tsub\n', '')),
            'a mount line on the host': lambda r: r.__setitem__(5, r[5] + 'mount\tx /w/nl-host/x zfs rw 0 0\n'),
            'the mount step ran': lambda r: r.__setitem__(6, r[6] + 'step mount 3 4\n'),
        }
        for case, label in self.DOTS:
            for name, plant in faults.items():
                if name == 'the mount step ran' and label.startswith('browse'):
                    continue
                self.assertNotEqual(self.judge(case, label, plant), [], f'{label}: {name}')

    def test_the_restore_names_the_dots_after_its_own_words_and_the_browse_without(self):
        self.assertNotEqual(self.judge('dd', 'restore-dd', err_plant(rc.DOTS_RESTORE, '')), [])
        self.assertNotEqual(self.judge('dd', 'restore-dd', err_plant(rc.DOTS_RESTORE,
                                                                     'mount points outside the altroot: ')), [],
                            'the words before M3.5b')
        r = case_run('dd', 'browse-dd')
        self.assertNotIn(rc.DOTS_RESTORE, r[3])

    def test_each_fault_of_a_refusal_is_caught(self):
        faults = {
            'exit 0': lambda r: r.__setitem__(2, 0),
            'no words': lambda r: r.__setitem__(3, 'skyzfs-agent: error: cannot mount\n'),
            'words twice': lambda r: r.__setitem__(3, r[3] + r[3]),
            'another real path': err_plant(' is /w/', ' is /w/other/'),
            'the altroot as given': err_plant('altroot /real/', 'altroot /r/'),
            'another member': lambda r: r.__setitem__(3, r[3].replace('/b: its', '/x: its')
                                                      .replace('/c: its', '/x: its')),
            'nothing mounted before': unmounts_plant(lambda m: [x for x in m if '/ein/real' not in x[1]
                                                                and not x[1].endswith('/esc')]),
            'one mounted elsewhere': unmounts_plant(lambda m: [[s, '/x' if p.endswith('/ein/real') else p]
                                                               for s, p in m]),
            'the member mounted': unmounts_plant(lambda m: m + [[m[0][0].split('@')[0].split('/')[0] + '/esc/b' + (
                '@' + m[0][0].split('@')[1] if '@' in m[0][0] else ''), '/x']]),
            'a mount on the host': unmounts_plant(lambda m: m + [['skz-a', '/w/esc-host/d'],
                                                                  ['skz-b', '/w/dd-host/m']]),
            'left mounted after the undo': mounts_plant(lambda m: m + [['skze', '/real/alts/x/skzcut', ['rw']]]),
            'still imported': lambda r: r[4].update(datasets=['skze'], readonly='on'),
            'not exported by the undo': lambda r: r.__setitem__(6, r[6].replace('undo export ', 'undo exported ')),
            'no words of the undo': err_plant(' made is undone: ', ' made is left: '),
            'the words before c2c5d83': err_plant('; mounted before it: ', '; mounted before it and left mounted: '),
            'an entry in the host': lambda r: r.__setitem__(5, r[5] + 'entry\tskzcut\n'),
            'a case entry missing': lambda r: r.__setitem__(5, r[5].replace('entry\tsub\n', '')
                                                            if 'sub' in r[5] else r[5] + 'entry\tsub\n'),
            'a mount line on the host': lambda r: r.__setitem__(5, r[5] + 'mount\tx /w/esc-host zfs rw 0 0\n'),
        }
        for case, label in self.RUNS:
            for name, plant in faults.items():
                if name == 'the words before c2c5d83' and label.startswith('browse'):
                    continue  # a browse names nothing mounted before it
                self.assertNotEqual(self.judge(case, label, plant), [], f'{label}: {name}')

    def test_the_restore_names_what_it_left_mounted(self):
        for case, label in (('esc', 'restore-esc'),):
            for plant in (err_plant('; mounted before it: ', '; '),
                          err_plant('mounted before it: skz', 'mounted before it: none skz'),
                          unmounts_plant(lambda m: m + [[m[0][0] + '/extra', '/real/x']])):
                self.assertNotEqual(self.judge(case, label, plant), [], label)
            self.assertNotEqual(self.judge(case, label, unmounts_plant(lambda m: m[:0])), [])
        # A browse names none, and is not held to it.
        r = case_run('esc', 'browse-esc')
        self.assertNotIn('mounted before it', r[3])

    def test_the_restore_names_the_clone_and_the_browse_node_as(self):
        swap = {'restore-esc': ('skze/esc/b:', 'skzcut/esc/b:'), 'browse-esc': ('skzcut/esc/b:', 'skzf/esc/b:')}
        for label, (old, new) in swap.items():
            self.assertNotEqual(self.judge(label.split('-')[1], label, err_plant(old, new)), [], label)

    def test_each_fault_of_the_heads_is_caught(self):
        faults = {
            'exit 1': lambda r: r.__setitem__(2, 1),
            'hl/c not unplaced': lambda r: r.__setitem__(6, r[6].replace('fact browse_unplaced skzcut/hl/c', 'x')),
            'another unplaced': lambda r: r.__setitem__(6, r[6] + 'fact browse_unplaced skzcut/dd/c x\n'),
            'dd/c through the link': mounts_plant(lambda m: [[s, p.replace('/dd/m', '/w/dd-host/m'), o]
                                                             for s, p, o in m]),
            'dd/c not mounted': mounts_plant(lambda m: m[:2]),
            'a host entry': lambda r: r.__setitem__(5, r[5] + 'entry\tm\n'),
            # The other guard (mount_read_only) skipped them: the resolver
            # did not refuse (#232's third look).
            'hf/c skipped by the mount': lambda r: r.__setitem__(6, r[6].replace(
                'skzcut/hf/c error:_cannot_resolve_/r/skzcut/hf/c:_/r/skzcut/hf/c:_not_a_directory',
                'skzcut/hf/c error:_no_place_at_/r/skzcut/hf/c:_File_exists_(os_error_17)')),
            'hl/c skipped by the mount': lambda r: r.__setitem__(6, r[6].replace(
                'skzcut/hl/c error:_cannot_resolve_', 'skzcut/hl/c error:_no_place_at_')),
            'hf/c and hl/c reasons swapped': lambda r: r.__setitem__(6, r[6].replace(
                'not_a_directory', 'X').replace('a_dangling_symbolic_link', 'not_a_directory').replace(
                'X', 'a_dangling_symbolic_link')),
        }
        for name, plant in faults.items():
            self.assertNotEqual(self.judge('hd', 'head-hd', plant), [], name)

    def test_unplaced_why(self):
        self.assertEqual(rc.unplaced_why('fact browse_unplaced a/b why_it\nfact browse_unplaced c\nfact x a/z q\n'),
                         {'a/b': 'why_it', 'c': ''})

    def test_unplaced(self):
        self.assertEqual(rc.unplaced('fact browse_unplaced a/b why it\nfact browse_unplaced c\nfact x a/z\n'
                                     'fact browse_unplaced a/a e\n'), ['a/a', 'a/b'])

    def test_read_host(self):
        self.assertEqual(rc.read_host('alt\t/a\nentry\tx\nmount\tm l\n'), ('/a', ['x'], ['m l']))
        for bad in ('', 'entry\tx\n', 'alt\t/a\nalt\t/b\n', 'alt\t/a\nother\tx\n'):
            with self.assertRaises(rc.RigError, msg=bad):
                rc.read_host(bad)

    def lines(self, case, plant=None, verdicts=(), skip=False):
        d = self.d = tempfile.mkdtemp(prefix='restore-case-')
        self.addCleanup(shutil.rmtree, d)

        def put(fn, text):
            with open(os.path.join(d, fn), 'w') as fh:
                fh.write(text)

        def text_of(fn):
            p = os.path.join(d, fn)
            if not os.path.exists(p):
                raise rc.RigError(f'no {fn}')
            with open(p) as fh:
                return fh.read()
        if not skip:
            put_cases(put, plant)
        return rc.case_lines(case, d, text_of, list(verdicts))

    def test_case_lines(self):
        for case, keys in (('esc', ('d_escape_restore', 'd_escape_browse')),
                           ('dd', ('d_dotdot_restore', 'd_dotdot_browse')),
                           ('nl', ('d_nologin_restore',)), ('hd', ('d_head_unplaced',))):
            got = self.lines(case)
            self.assertEqual([(k, v) for k, v, _d in got], [(k, 'ok') for k in keys], case)
            got = self.lines(case, lambda label, r: r.__setitem__(2, 7) if label.split('-')[0] in
                             ('browse', 'head') else None)
            want = [(keys[0], 'ok'), (keys[1], 'FAILED')] if len(keys) == 2 else [(keys[0], 'FAILED')]
            if case == 'nl':
                want = [(keys[0], 'ok')]
            self.assertEqual([(k, v) for k, v, _d in got], want, case)

    def test_a_case_file_not_as_the_course_writes_it_is_the_rigs_error(self):
        for case in CASE_E:
            for text in (f't2\t{CASE_E[case]["t"]}\nmnt\t/skzcut\nhost\t/w/h\nnodea\tskzcut\n',
                         ''.join(f'{k}\t{v}\n' for k, v in CASE_E[case].items()) + 'more\tx\n'):
                def put_after(label, r, case=case, text=text):
                    with open(os.path.join(self.d, f'{case}.tsv'), 'w') as fh:
                        fh.write(text)
                with self.assertRaises(rc.RigError, msg=f'{case}: {text!r}'):
                    self.lines(case, put_after)

    def test_a_case_not_run_is_na_only_after_its_publish_failed(self):
        for case in CASE_E:
            got = self.lines(case, verdicts=[(f'publish_{case}', 'ended 1')], skip=True)
            self.assertEqual({v for _k, v, _d in got}, {'NA'}, case)
            other = 'publish_esc' if case == 'dd' else 'publish_dd'
            for verdicts in ((), [('publish_exit', 'ended 1')], [(other, '')]):
                with self.assertRaises(rc.RigError):
                    self.lines(case, verdicts=verdicts, skip=True)


class BarTests(unittest.TestCase):
    """The bar on the altroot's parent: each refusal ends 5 before
    anything; the rig's directories for it are as the bar refuses."""

    def run_of(self, kind, words=None, **kw):
        """A run of the bar as the agent ends it: exit 5, with its words
        on the directory of /w/skz-bar-KIND (bar_words), and nothing
        imported or mounted."""
        words = words or self.words(kind)
        r = {'rc': 5, 'out': '', 'err': f'skyzfs-agent: refused: {words}\n',
             'seen': ({'datasets': [], 'mounts': []} if kind == 'restore'
                      else {'readonly': 'not imported', 'mounts': []})}
        r.update(kw)
        return r

    @staticmethod
    def alt(kind):
        return '/w/skz-bar-restore/alt' if kind == 'restore' else '/w/skz-bar-browse/d/alt'

    def words(self, kind):
        return rc.bar_words(f'bar-{kind}', self.alt(kind))

    def test_the_words(self):
        self.assertEqual(self.words('restore'), "the altroot's private directory does not keep other users out "
                         "(design §5.4): /w/skz-bar-restore has mode 0750: no group or other bit may be set")
        self.assertEqual(self.words('browse'), "the altroot's private directory does not keep other users out "
                         "(design §5.4): /w/skz-bar-browse has mode 0777, and is not sticky: another user can "
                         "write in it")

    def test_the_rigs_directories_are_what_the_words_name(self):
        """BARS wired as main runs them: for each, Node.bar_alt makes the
        directory whose mode BAR_WHY names, at the place bar_words names,
        and the altroot itself is not made (#232's second look)."""
        self.assertEqual([(k, c, lb) for k, c, lb, _p in rc.BARS],
                         [('d_bar_restore', 'restore', 'bar-restore'), ('d_bar_browse', 'browse', 'bar-browse')])
        with tempfile.TemporaryDirectory() as d:
            node = mock.Mock(alts=os.path.join(d, 'alts'))
            os.mkdir(node.alts)
            for _key, cmd, label, _pool in rc.BARS:
                with self.subTest(label=label):
                    alt = rc.Node.bar_alt(node, label)
                    self.assertFalse(os.path.exists(alt))
                    top = os.path.join(d, f'skz-{label}')
                    words = rc.bar_words(label, alt)
                    self.assertIn(f'{top} has mode', words)
                    mode = os.stat(top).st_mode & 0o7777
                    self.assertIn('has mode %04o' % mode, words)
                    if cmd == 'browse':
                        self.assertEqual(os.stat(os.path.dirname(alt)).st_mode & 0o7777, 0o700,
                                         'the browse\'s parent is private: the bar is the one above')
                    else:
                        self.assertEqual(os.path.dirname(alt), top)

    def test_as_it_should_be(self):
        with tempfile.TemporaryDirectory() as d:
            for kind in ('restore', 'browse'):
                self.assertEqual(rc.bar_judge(kind, self.run_of(kind), d, f'bar-{kind}', self.words(kind)), [], kind)

    def test_each_fault_is_caught(self):
        with tempfile.TemporaryDirectory() as d:
            for kind in ('restore', 'browse'):
                label = f'bar-{kind}'
                words = self.words(kind)
                other = 'restore' if kind == 'browse' else 'browse'
                steps = rc.RESTORE_STEPS if kind == 'restore' else rc.BROWSE_STEPS
                imported = ({'datasets': ['skzd0'], 'mounts': []} if kind == 'restore'
                            else {'readonly': 'on', 'mounts': []})
                for name, r in (('exit 1', self.run_of(kind, rc=1)), ('exit 0', self.run_of(kind, rc=0)),
                                ('a step', self.run_of(kind, out=f'step {steps[0]} 1 2\n')),
                                ('imported', self.run_of(kind, seen=imported)),
                                ('mounted', self.run_of(kind, seen=dict(self.run_of(kind)['seen'],
                                                                        mounts=[['p', '/a', ['rw']]]))),
                                # B3: another refusal first, no words, the other bar's, one more reason, twice.
                                ('another refusal', self.run_of(kind, words='the altroot /w/x exists: give a new one')),
                                ('no words', self.run_of(kind, err='')),
                                ("the other bar's", self.run_of(kind, words=self.words(other))),
                                ('a reason more', self.run_of(kind, words=words + '; /w is owned by uid 7')),
                                ('not the agent', self.run_of(kind, err=f'zpool: {words}\n')),
                                ('twice', self.run_of(kind, err=f'skyzfs-agent: refused: {words}\n' * 2))):
                    self.assertNotEqual(rc.bar_judge(kind, r, d, label, words), [], f'{kind}: {name}')
                with open(os.path.join(d, f'{label}-serve.out'), 'w'):
                    pass
                self.assertNotEqual(rc.bar_judge(kind, self.run_of(kind), d, label, words), [], f'{kind}: served')

    def link_run(self, d, kind, words=True, **kw):
        to = os.path.join(d, 'to')
        os.makedirs(to, exist_ok=True)
        link = os.path.join(d, 'skz-link')
        alt, give = (os.path.join(link, 'alt'), os.path.join(to, 'alt')) if kind == 'restore' else (link, to)
        err = (f"skyzfs-agent: refused: the altroot {alt} holds a symbolic link: {link} holds {to}. ZFS is given "
               f"the altroot as typed, so its path must hold no link (design §5.4): give {give}\n"
               "skyzfs-agent: nothing was made\n") if words else 'skyzfs-agent: refused: no\n'
        return self.run_of(kind, err=err, **kw), link, to

    def test_a_link_as_it_should_be_and_each_fault(self):
        for kind in ('restore', 'browse'):
            with tempfile.TemporaryDirectory() as d:
                r, link, to = self.link_run(d, kind)
                self.assertEqual(rc.link_judge(kind, r, d, f'link-{kind}', link, to), [], kind)
                for name, (r2, link2, to2) in (('exit 1', self.link_run(d, kind, rc=1)),
                                               ('no words', self.link_run(d, kind, words=False)),
                                               ('a step', self.link_run(d, kind, out='step resolve 1 2\n'))):
                    self.assertNotEqual(rc.link_judge(kind, r2, d, f'link-{kind}', link2, to2), [], f'{kind}: {name}')
                other = os.path.join(d, 'other')
                os.makedirs(other, exist_ok=True)
                self.assertNotEqual(rc.link_judge(kind, r, d, f'link-{kind}', link, other), [],
                                    f'{kind}: another target')
                os.mkdir(os.path.join(to, 'alt'))
                self.assertNotEqual(rc.link_judge(kind, r, d, f'link-{kind}', link, to), [], f'{kind}: made')

    def test_the_link_directories(self):
        with tempfile.TemporaryDirectory() as d:
            node = rc.Node.__new__(rc.Node)
            node.alts = os.path.join(d, 'alts')
            os.mkdir(node.alts, 0o700)
            for label, tail in (('link-restore', 'alt'), ('link-browse', None)):
                for _again in (1, 2):
                    if _again == 2:
                        shutil.rmtree(os.path.join(node.alts, f'to-{label}'))
                    alt, link, to = node.link_alt(label)
                    self.assertEqual(link, os.path.join(d, f'skz-{label}'))
                    self.assertEqual(os.readlink(link), to)
                    self.assertEqual(to, os.path.join(node.alts, f'to-{label}'))
                    self.assertEqual(os.stat(to).st_mode & 0o7777, 0o700)
                    self.assertEqual(alt, os.path.join(link, tail) if tail else link)
                    self.assertEqual(os.listdir(to), [])
                    self.assertFalse(os.path.exists(os.path.join(to, 'alt')))

    def test_the_bar_directories(self):
        with tempfile.TemporaryDirectory() as d:
            node = rc.Node.__new__(rc.Node)
            node.alts = os.path.join(d, 'alts')
            alt = node.bar_alt('bar-restore')
            self.assertEqual(alt, os.path.join(d, 'skz-bar-restore', 'alt'))
            self.assertEqual(os.stat(os.path.dirname(alt)).st_mode & 0o7777, 0o750)
            alt = node.bar_alt('bar-browse')
            self.assertEqual(alt, os.path.join(d, 'skz-bar-browse', 'd', 'alt'))
            self.assertEqual(os.stat(os.path.dirname(alt)).st_mode & 0o7777, 0o700)
            self.assertEqual(os.stat(os.path.dirname(os.path.dirname(alt))).st_mode & 0o7777, 0o777)
            # Made afresh each time.
            open(os.path.join(d, 'skz-bar-browse', 'left'), 'w').close()
            node.bar_alt('bar-browse')
            self.assertEqual(os.listdir(os.path.join(d, 'skz-bar-browse')), ['d'])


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
                 't-canmount.tsv': f'{POOL}\ton\n',
                 't-received.tsv': '',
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

    def test_a_premise_met_goes_on_to_the_runs(self):
        # With no run kept, the next step is the rig's error.
        self.row(49)
        got, lines = self.main()
        self.assertEqual((got, lines['premise_later_cut'], lines['rig_error']), (2, 'ok', 'ERROR'))

    def course(self, plant=None):
        """Every file of the course up to the controls of the agent."""
        self.row(49)
        self.put('nodea.tsv', 'pool\tskzcut\t-\nguid\t4660\t-\ndata\t/dev/loop0\t7,0\nlog\t/dev/loop1\t7,1\n'
                 'logfile\t/w/rlog.img\t-\n')
        self.put('rcv-sources.tsv', 'mountpoint\treceived\nquota\treceived\nfilesystem_limit\treceived\n'
                 'snapshot_limit\tlocal\n')
        self.put('rcv-cases.tsv', ''.join(f'{POOL}/{n}\t{p}\t{v}\t{v}\treceived\n' for n, p, v in
                                          (('rcvx', 'mountpoint', '/x'), ('rcvx', 'canmount', 'on'),
                                           ('rcvoff', 'mountpoint', '/o'), ('rcvoff', 'canmount', 'off'),
                                           ('rcvn', 'snapshot_limit', 'none'))))
        out = ''.join(f'step {s} {i * 10} {i * 10 + 5}\n' for i, s in enumerate(rc.RESTORE_STEPS))
        out += 'fact logs_removed 0\nfact mounted_early 0\n' + generic_out() + STEP_FACTS
        bout = ''.join(f'step {s} {i * 10} {i * 10 + 5}\n' for i, s in enumerate(rc.BROWSE_STEPS))
        bout += 'fact logs_removed 0\n'
        node_a = rc.mount_rows(MOUNTS_A)
        restored = {'alt': '/alt', 'datasets': ['skzr'], 'snapshots': ['skzr@' + T], 'holds': [],
                    'local': {'skzr': {'mountpoint': '/skzcut'}}, 'received': {},
                    'mounts': [('skzr', '/alt/skzcut', ['rw'])],
                    'digest': {'skzr': {}}, 'logs': ['950']}
        runs = {'restore': (out, looks_for(out, node_a), restored),
                'browse': (bout, [{'i': 1, 'point': 'end', 'mounts': [list(m) for m in node_a]}],
                           {'alt': '/alt', 'readonly': 'on', 'mounts': [('skzb@' + T, '/alt/skzcut', ['ro'])],
                            'guids': {'skzb@' + T: 1}, 'digest': {'/alt/skzcut': {}}})}
        for label, (o, looks, seen) in runs.items():
            self.put(f'{label}.rc', '0\n')
            self.put(f'{label}.out', o)
            self.put(f'{label}.err', '')
            self.put(f'{label}-looks.jsonl', ''.join(json.dumps(lk) + '\n' for lk in looks))
            self.put(f'seen-{label}.json', json.dumps(seen))
            os.makedirs(os.path.join(self.r, f'{label}-strace'))
            for tid, text in trace_of([]).items():
                self.put(f'{label}-strace/run.{tid}', text + '\n')
        with open(os.path.join(self.r, 'restore-manifest'), 'wb') as fh:
            fh.write(manifest_bytes([member(POOL, 1, {'mountpoint': '/skzcut'})]))
        put_cases(self.put)
        offline = STATUS.replace('/dev/loop1  ONLINE ', '/dev/loop1  OFFLINE')
        caps = {'m0': cap('m0', events=evs(ev(1))), 'm1': cap('m1', events=evs(ev(1), ev(2))),
                'm2': cap('m2', events=evs(ev(1), ev(2), ev(3)), writer=(30, 40))}
        trips = {'ctl_c_online': dict(status=offline, wops=0.0,
                                      events=evs(ev(1), ev(2, 'resource.fs.zfs.statechange'))),
                 'ctl_c_events': dict(events=evs(ev(1), ev(2, 'sysevent.fs.zfs.vdev_online'))),
                 'ctl_c_mounts': dict(mounts=MOUNTS_A.replace('skzcut/w /skzcut/w zfs rw 0 0\n', '')),
                 'ctl_c_target': dict(mounts=MOUNTS_A + 'skz-ctl /skz-m tmpfs rw 0 0\n'),
                 'ctl_c_writer': dict(writer=(50, 50))}
        if plant:
            plant(caps, trips)
        for key, kw in trips.items():
            caps[key + '-b'] = cap(key + '-b', events=evs(ev(1)))
            caps[key + '-a'] = cap(key + '-a', **dict(dict(events=evs(ev(1))), **kw))
        for label, c in caps.items():
            self.put(f'c-status-{label}.txt', c['status'])
            self.put(f'c-status-{label}.txt.rc', c['status_rc'] + '\n')
            self.put(f'c-mounts-{label}.txt',
                     ''.join(f'{s} {mp} {k} {",".join(o)} 0 0\n' for s, mp, k, o in c['mounts']))
            self.put(f'c-iostat-{label}.txt', c['iostat'])
            self.put(f'c-events-{label}.txt', c['events'])
            self.put(f'c-events-{label}.txt.rc', c['events_rc'] + '\n')
            self.put(f'c-writer-{label}.txt', ' '.join(str(x) for x in c['writer']) + '\n')

    def test_the_whole_course_up_to_the_controls(self):
        self.course()
        got, lines = self.main()
        bad = {k: v for k, v in lines.items() if v not in ('ok', 'INFO', 'NA', 'CAUGHT')}
        self.assertEqual(bad, {'rig_error': 'ERROR'}, 'the controls\' runs need the agent')
        self.assertEqual(got, 2)
        for k in rc.C_SUBS + ('rec_c', 'rec_c_tool', 'premise_c_node_a', 'premise_pause_points', 'd_restore_early',
                              'd_browse_exit', 'manifest_members'):
            self.assertEqual(lines[k], 'ok', k)
        for k in tuple(rc.C_EXPECTED) + ('ctl_c_tool',):
            self.assertEqual(lines[k], 'CAUGHT', k)
        self.assertEqual((lines['info_c_opens'], lines['browse_overlay'], lines['rec_b']), ('INFO', 'NA', 'NA'))
        self.assertEqual(lines['info_count_limits'], 'INFO')
        self.assertEqual(lines['info_rcv_cases'], 'INFO')
        for k in ('d_escape_restore', 'd_escape_browse', 'd_dotdot_restore', 'd_dotdot_browse', 'd_nologin_restore',
                  'd_head_unplaced'):
            self.assertEqual(lines[k], 'ok', k)

    def test_the_tools_open_is_a_verdict(self):
        self.course()
        # In the thread the tool spawned, through its PID namespace (B1).
        with open(os.path.join(self.r, 'browse-strace', 'run.103'), 'a') as fh:
            fh.write('openat(AT_FDCWD, "/dev/loop1", O_RDONLY) = 5</dev/loop1<block 7:1>>\n')
        got, lines = self.main()
        self.assertEqual((got, lines['rec_c_tool'], lines['rec_c'], lines['ctl_c_tool']),
                         (1, 'FAILED', 'FAILED', 'ERROR'))

    def test_a_control_not_caught_is_a_verdict(self):
        def missed(_caps, trips):
            trips['ctl_c_target'] = {}
        self.course(missed)
        got, lines = self.main()
        self.assertEqual((got, lines['ctl_c_target'], lines['rec_c']), (1, 'FAILED', 'ok'))

    def test_a_window_not_whole_is_the_rigs(self):
        def gap(caps, trips):
            caps['m2'] = cap('m2', events=evs(ev(1), ev(2), ev(4)), writer=(30, 40))
        self.course(gap)
        got, lines = self.main()
        self.assertEqual((got, lines['rec_c_events'], lines['rec_c']), (2, 'ERROR', 'ERROR'))


if __name__ == '__main__':
    unittest.main()
