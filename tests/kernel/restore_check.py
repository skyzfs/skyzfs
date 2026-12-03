#!/usr/bin/env python3
"""The restore rig's check (M3 N2; design §5.4 and §9 (d)): "restore and
browse of snap/t from a cut published later than t show t's content".

Usage: restore_check.py NAME DIR LOG BASE DEV_BYTES [LOG_DEVICE_IMAGE]
       restore_check.py digest DATASET DIR

Called by tests/kernel/cut-record.sh as its CUT_CHECK after the course
rlater (tests/kernel/restore-record.sh, which says what DIR/r holds),
recorded through the daemon with its uploads (CUT_UPLOAD=1). LOG and
BASE are not read. Environment: as nodeb_check.py's (SKZ_NODEB,
SKZ_S3_ENDPOINT, SKZ_S3_BUCKET and the keys). The volume in object
storage is `cut-NAME`. `digest` is the course's: each regular file
beneath DIR on DIR's own file system, as `DATASET PATH SHA-256` lines
(tab-separated).

On node B, once node A's pool is exported, it runs the stand-in
(restore_agent.py; the real `skyzfs-agent restore` takes its place when
it lands):

- course_PIN: what the course saw the agent or the daemon do wrong
  (DIR/r/verdicts.tsv: a publish that failed or did not end, a publish
  that left no snap/T, a daemon that did not stop 0 on SIGTERM), each an
  ERROR line;
- cut_holds_t: snap/T has a row that reads, and its cut's group is at
  or past T's createtxg; premise_later_cut: the cut's group is at or
  past the group synced after the newer snapshot and its hold, so the
  cut holds every change;
- manifest_members: the manifest's members are node A's datasets at T,
  by the GUIDs of their @T, with their types, GUIDs and local
  properties.

These four are the input the restore's verdict needs, and where one
does not hold it is the rig's error (exit 2), not a verdict: the
publish, the cut and the daemon are judged by the agent, cut and publish
rigs. A cut published as T without T breaks design §5.2 and the line
says so; it is still exit 2 here.

- a restore, under another pool name and an altroot, and its lines
  d_restore_exit, d_restore_steps (the `step` lines, in order, on one
  clock), d_restore_names (the datasets are the members, by their names
  at T: none renamed, moved or made after T), d_restore_snapshots (each
  member's @T and nothing else: the newer snapshot rolled back),
  d_restore_holds (no hold left), d_restore_local (each member's local
  properties are its local properties at T, mountpoints as stored; by
  the lead's ruling on design §5.4, a local canmount=on that T lacks,
  which the mount step sets, and none of quota, refquota, reservation
  or refreservation that T lacks, which cannot be inherited, are taken
  as T's and named in info_local_accepted),
  d_restore_early (nothing of the pool mounted before the mount step:
  design §5.4's "before anything is mounted", looked at after each step
  from the import to the rollback and after each `zfs set` and `zfs
  inherit`), d_restore_mounts (each member mounted at its place at T
  under the altroot, and nothing else of the pool mounted), d_restore_content
  (each member's files are its files at T; the line says how many were
  compared), d_restore_logs_removed (the log devices the rewrite removed
  are node A's), d_restore_log (one local log device, not node A's);
- a browse, read-only, and its lines d_browse_exit, d_browse_steps,
  d_browse_logs_removed, d_browse_readonly, d_browse_live (no live
  dataset mounted), d_browse_mounts (each member's @T, by GUID, mounted
  read-only at its place at T, and nothing else) and d_browse_content;
- the controls: a restore with no rollback (ctl_rollback), no destroys
  (ctl_destroys), no renames back (ctl_renames), no properties
  (ctl_properties), one that mounts the root right after the import
  (ctl_early), one with the ruling's guards left out (ctl_unguarded: no
  canmount=off and no `zfs set -u`, as on #200's first runs, where
  setting m's mountpoint and inheriting m/i's mounted them), and a
  browse of the live datasets (ctl_head). Each
  must make exactly the lines of the table EXPECTED fail, in either
  direction: a control that one line fewer or one line more catches is
  a FAILED line, so that each line is shown to work by a control and
  changing what the rig catches means changing the table on purpose.
  d_restore_early is left out of the other restore controls' judgement:
  whether the properties step mounts is the restore's own line, and
  ctl_early and ctl_unguarded are its controls;
- info_mount: how the restore's mount step mounted the members: by
  setting canmount, or with `zfs mount` where that did not mount;
- info_zfs_set_u: whether this zfs sets a property without mounting
  (`zfs set -u`), from its usage text, for the ruling on
  d_restore_early;
- recorded and not judged: rec_a_restore and rec_a_browse (the steps'
  times; the clone is a full copy, criterion (a) needs the daemon's
  clone), rec_b (NA: no cache policy and no lazy fetch yet), rec_c (NA:
  the stand-in rewrites the GUID in the kernel, with the original
  exported), browse_overlay (NA until a daemon is under the clone).

Exit: 0 when every line holds, 1 when a line is FAILED (a restore or a
browse with a wrong result, or a control that differs from EXPECTED), 2
for the rig's own error (an ERROR line).
"""
import hashlib
import os
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import restore_agent  # noqa: E402
from cut_check import RigError  # noqa: E402

CONTROLS = (('ctl_rollback', 'restore', ['--skip', 'rollback']),
            ('ctl_destroys', 'restore', ['--skip', 'destroys']),
            ('ctl_renames', 'restore', ['--skip', 'renames']),
            ('ctl_properties', 'restore', ['--skip', 'properties']),
            ('ctl_early', 'restore', ['--mount-early']),
            ('ctl_unguarded', 'restore', ['--unguarded']),
            ('ctl_head', 'browse', ['--head']))
# The lines each control must make fail, and no others, on the course's
# pool (restore-record.sh): without the rollback the files and the newer
# snapshot are the cut's; without the destroys a/c (gone aside with a
# and back) and new stay, with their snapshots; without the renames the
# members stay under their names aside, mounted there; without the
# properties the local ones and m's and m/i's places are the cut's; the
# root mounted after the import is mounted early, and canmount=off at
# the members step unmounts it; without the guards the properties step
# mounts m and m/i (run 47012872868, before the ruling); a browse of the heads
# mounts live datasets, whose GUIDs and files are the cut's.
EXPECTED = {
    'ctl_rollback': ('d_restore_content', 'd_restore_snapshots'),
    'ctl_destroys': ('d_restore_names', 'd_restore_snapshots'),
    'ctl_renames': ('d_restore_mounts', 'd_restore_names', 'd_restore_snapshots'),
    'ctl_properties': ('d_restore_local', 'd_restore_mounts'),
    'ctl_early': ('d_restore_early',),
    'ctl_unguarded': ('d_restore_early',),
    'ctl_head': ('d_browse_content', 'd_browse_live', 'd_browse_mounts'),
}

# The controls of d_restore_early, which the others leave out.
EARLY_CONTROLS = ('ctl_early', 'ctl_unguarded')


def flat(text):
    return ' '.join(str(text).split())


def run(cmd, timeout=600):
    try:
        p = subprocess.run(cmd, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                           timeout=timeout, check=False)
    except subprocess.TimeoutExpired:
        raise RigError(f'{" ".join(cmd)}: no end in {timeout} s')
    return p.returncode, p.stdout, p.stderr


def must(cmd, timeout=600):
    rc, out, err = run(cmd, timeout)
    if rc:
        raise RigError(f'{" ".join(cmd)}: exit {rc}: {flat(err or out)[-300:]}')
    return out


def digest_dir(top):
    """{path: SHA-256} of the regular files beneath top on top's own file
    system (a child dataset's mount, or a snapshot's, is not walked). The
    working directory is as it was after, also when a read fails (it
    would hold the mount busy)."""
    prev = os.getcwd()
    os.chdir(top)  # a snapshot's directory mounts when entered
    try:
        dev = os.stat('.').st_dev
        out = {}
        for d, dirs, files in os.walk('.'):
            dirs[:] = sorted(x for x in dirs if os.lstat(os.path.join(d, x)).st_dev == dev)
            for f in files:
                p = os.path.join(d, f)
                st = os.lstat(p)
                if st.st_dev != dev or not (st.st_mode & 0o170000) == 0o100000:
                    continue
                h = hashlib.sha256()
                with open(p, 'rb') as fh:
                    for chunk in iter(lambda: fh.read(1 << 20), b''):
                        h.update(chunk)
                out[os.path.normpath(p)] = h.hexdigest()
    finally:
        os.chdir(prev)
    return out


def tsv(text, n):
    return [ln.split('\t') for ln in text.splitlines() if ln and len(ln.split('\t')) == n]


def read_t(text_of):
    """Node A's facts at T, from the course's files."""
    t = text_of('name.txt').strip()
    if not t:
        raise RigError('no name.txt')
    f = {'t': t}
    f['datasets'] = {n: (k, int(g)) for n, k, g in tsv(text_of('t-datasets.tsv'), 3)}
    if not f['datasets']:
        raise RigError('t-datasets.tsv lists no dataset')
    f['pool'] = min(f['datasets'], key=len)
    f['mountpoints'] = {n: (v, s) for n, v, s in tsv(text_of('t-mountpoints.tsv'), 3)}
    f['local'] = {n: {} for n in f['datasets']}
    for n, k, v in tsv(text_of('t-local.tsv'), 3):
        f['local'].setdefault(n, {})[k] = v
    f['snapguids'] = {}
    for s, g in tsv(text_of('t-snapshots.tsv'), 2):
        ds, _, name = s.partition('@')
        if name == t:
            f['snapguids'][ds] = int(g)
    f['digest'] = {n: {} for n in f['datasets']}
    for ds, p, h in tsv(text_of('t-digest.tsv'), 3):
        f['digest'].setdefault(ds, {})[p] = h
    later = tsv(text_of('later.tsv'), 3)
    if not later:
        raise RigError('no later.tsv of three fields')
    f['later_txg'], f['synced_txg'] = int(later[0][1]), int(later[0][2])
    try:
        f['t_txg'] = int(text_of('t-txg.txt').strip())
    except ValueError:
        raise RigError('t-txg.txt holds no group')
    f['logs'] = restore_agent.log_devices(text_of('t-status.txt'))
    return f


def snaprow_group(text):
    """The group of snap-row's row (field 3 of its 7), or None."""
    row = restore_agent.parse_snaprow(text).get('snaprow', [])
    if len(row) == 7 and row[2].isdigit():
        return int(row[2])
    return None


def judge_cut(g, f):
    """[(line, verdict, detail)] for the cut snap/T names, and whether
    the restore is to be run. Either line not holding is the rig's error:
    the input the restore's verdict needs is not there (a cut without T
    breaks design §5.2, which the cut and agent rigs judge)."""
    t = f['t']
    if g is None:
        return [('cut_holds_t', 'ERROR', f'node B finds no row of snap/{t} that reads')], False
    if g < f['t_txg']:
        return [('cut_holds_t', 'ERROR', f'snap/{t} names a cut at group {g}, before {t}\'s createtxg '
                 f'{f["t_txg"]}: published without {t} (design §5.2)')], False
    out = [('cut_holds_t', 'ok', f'snap/{t}\'s cut at group {g}, {t} created at {f["t_txg"]}')]
    if g < f['synced_txg']:
        out.append(('premise_later_cut', 'ERROR', f'snap/{t}\'s cut is at group {g}, before {f["synced_txg"]}, '
                    f'the group synced after the newer snapshot ({f["later_txg"]}) and its hold: the course '
                    f'did not publish from a cut that holds every change'))
        return out, False
    out.append(('premise_later_cut', 'ok', f'snap/{t}\'s cut at group {g}, the changes, the newer snapshot '
                f'({f["later_txg"]}) and its hold synced by {f["synced_txg"]}'))
    return out, True


def judge_control(key, r, err, judged):
    """(verdict, detail) of a control against EXPECTED."""
    if r != 0:
        return 'ERROR', f'the control did not run: exit {r}: {flat(err)[-300:]}'
    if key not in EARLY_CONTROLS:
        judged = {k: v for k, v in judged.items() if k != 'd_restore_early'}
    caught = tuple(sorted(k for k, b in judged.items() if b))
    want = tuple(sorted(EXPECTED[key]))
    if caught == want:
        return 'CAUGHT', f'by {" ".join(caught)}'
    if not caught:
        return 'FAILED', 'not caught: no line differs'
    return 'FAILED', f'caught by {" ".join(caught)}, EXPECTED {" ".join(want)}'


def logs_removed(out, f):
    """The rewrite's `fact logs_removed` against node A's log devices."""
    for ln in out.splitlines():
        p = ln.split()
        if p[:2] == ['fact', 'logs_removed']:
            got = sorted(p[3:])
            return [] if got == sorted(f['logs']) else [f'removed {" ".join(got) or "none"}, '
                                                         f'node A had {" ".join(sorted(f["logs"])) or "none"}']
    return ['no fact logs_removed: the rewrite did not run']


def mounted_early(out):
    """The stand-in's `fact mounted_early N SRC=WHERE...` -> [SRC=WHERE]."""
    for ln in out.splitlines():
        p = ln.split()
        if p[:2] == ['fact', 'mounted_early']:
            return p[3:]
    return ['no fact mounted_early: the restore did not reach its mount step']


def zfs_set_u(usage):
    """Whether `zfs set`'s usage text offers -u."""
    return any(ln.split()[:2] == ['set', '[-u]'] for ln in usage.splitlines())


class Report:
    """The check's lines and its exit: 1 when a line is FAILED (a verdict
    wins over the rig's error, as in cut-record.sh), else 2 when a line
    is ERROR, else 0."""

    def __init__(self, name):
        self.name, self.lines, self.failed, self.error = name, [], False, False

    def put(self, key, verdict, detail):
        self.failed |= verdict == 'FAILED'
        self.error |= verdict == 'ERROR'
        self.lines.append(f'{key}\t{verdict}\t{flat(detail)}')
        print(f'{self.name}: {key}: {verdict}: {flat(detail)}', flush=True)

    def holds(self, key, bad, good, verdict='FAILED'):
        """ok with GOOD when nothing is wrong, else VERDICT with what is."""
        if bad:
            self.put(key, verdict, '; '.join(bad))
        else:
            self.put(key, 'ok', good)

    @property
    def rc(self):
        return 1 if self.failed else 2 if self.error else 0


def course_lines(verdicts):
    """The course's verdicts.tsv as lines: each the rig's error (the
    input the restore's verdict needs is not there)."""
    return [(f'course_{pin}', 'ERROR', text) for pin, text in verdicts]


def read_verdicts(path):
    """[(pin, text)] of the course's verdicts.tsv, or []."""
    if not os.path.exists(path):
        return []
    with open(path, errors='replace') as fh:
        return [(p[0], p[1] if len(p) > 1 else '') for p in (ln.rstrip('\n').split('\t', 1) for ln in fh) if p[0]]


def manifest_members(f, manifest):
    """The members by their @T's GUID against node A's."""
    bad = []
    want = {n: (f['datasets'][n][0], f['datasets'][n][1], f['snapguids'].get(n)) for n in f['datasets']}
    got = {n: (k, g, sg) for n, k, g, sg, _l in manifest['members']}
    for n in sorted(set(want) | set(got)):
        if want.get(n) != got.get(n):
            bad.append(f'{n}: node A (type, GUID, @T GUID) {want.get(n)}, manifest {got.get(n)}')
    for n, _k, _g, _sg, local in manifest['members']:
        if n in f['local'] and local != f['local'][n]:
            bad.append(f'{n}: local {sorted(local.items())} in the manifest, node A {sorted(f["local"][n].items())}')
    return bad


def place_at_t(f, name, pool):
    """Where `name` (node A's) mounted at T, as the restored pool `pool`
    mounts it: as at T, but under the pool's own name where the root's
    mountpoint was the default (a browse keeps node A's)."""
    v, src = f['mountpoints'].get(name, ('-', '-'))
    if not v.startswith('/') or f['local'].get(name, {}).get('canmount', 'on') != 'on':
        return None
    root_v, root_src = f['mountpoints'].get(f['pool'], ('-', '-'))
    if pool and root_src == 'default' and src != 'local':
        old = '/' + f['pool']
        if v == old or v.startswith(old + '/'):
            v = '/' + pool + v[len(old):]
    return v


under = restore_agent.under


def mapped(name, f, pool):
    return restore_agent.mapped(name, f['pool'], pool)


def local_as_restored(have, at_t):
    """A member's local properties as the restore leaves them, held
    against those at T: a canmount=on that T lacks (the mount step sets
    it) and a none (0) of a property that cannot be inherited that T
    lacks are T's. -> (local, [what was taken as T's])."""
    out, took = dict(have), []
    if out.get('canmount') == 'on' and 'canmount' not in at_t:
        del out['canmount']
        took.append('canmount=on')
    for k in restore_agent.NOT_INHERITED:
        if k in out and k not in at_t and out[k] in ('0', 'none'):
            took.append(f'{k}={out.pop(k)}')
    return out, took


def accepted_local(f, seen, pool):
    """[member: what local_as_restored took as T's], for an INFO line."""
    out = []
    for n in sorted(f['datasets']):
        x = mapped(n, f, pool)
        took = local_as_restored(seen['local'].get(x, {}), f['local'].get(n, {}))[1]
        if took:
            out.append(f'{x}: {" ".join(took)}')
    return out


def mount_fact(out):
    """The stand-in's `fact mounted N by_canmount A explicit B`."""
    for ln in out.splitlines():
        p = ln.split()
        if p[:2] == ['fact', 'mounted'] and len(p) == 7:
            return f'{p[2]} mounted: {p[4]} by setting canmount, {p[6]} with zfs mount'
    return 'no fact mounted: the restore did not reach its mount step'


def judge_restore(f, seen, pool, alt):
    """seen -> ({line: [what is wrong]}, the content line's count) for a
    restore into pool under alt."""
    bad = {}
    want = {mapped(n, f, pool): n for n in f['datasets']}
    have = set(seen['datasets'])
    bad['d_restore_early'] = [f'mounted before the mount step (dataset=where first seen): {" ".join(seen["early"])}'] \
        if seen.get('early') else []
    bad['d_restore_names'] = ([f'missing {x}' for x in sorted(set(want) - have)]
                              + [f'not a member {x}' for x in sorted(have - set(want))])
    wsnaps = {f'{x}@{f["t"]}' for x in want}
    hs = set(seen['snapshots'])
    bad['d_restore_snapshots'] = ([f'missing {x}' for x in sorted(wsnaps - hs)]
                                  + [f'left {x}' for x in sorted(hs - wsnaps)])
    bad['d_restore_holds'] = [f'{s} {tag}' for s, tag in seen['holds']]
    bl, bm, bc = [], [], []
    mounted = {src: mp for src, mp, _o in seen['mounts']}
    bm += [f'not a member mounted: {src} at {mp}' for src, mp, _o in seen['mounts'] if src not in want]
    compared, places = 0, 0
    for x, n in sorted(want.items()):
        if x not in have:
            continue
        loc = local_as_restored(seen['local'].get(x, {}), f['local'].get(n, {}))[0]
        if loc != f['local'].get(n, {}):
            bl.append(f'{x}: {sorted(loc.items())}, at T {sorted(f["local"].get(n, {}).items())}')
        if f['datasets'][n][0] != 'filesystem':
            continue
        place = place_at_t(f, n, pool)
        if place is None:
            if x in mounted:
                bm.append(f'{x} mounted at {mounted[x]}, at T nowhere')
            continue
        places += 1
        if mounted.get(x) != under(alt, place):
            bm.append(f'{x} at {mounted.get(x)}, want {under(alt, place)}')
            continue
        compared += 1
        got = seen['digest'].get(x)
        if got != f['digest'].get(n, {}):
            bc.append(f'{x}: {diff(f["digest"].get(n, {}), got or {})}')
    bad['d_restore_local'] = bl
    bad['d_restore_mounts'] = bm
    bad['d_restore_content'] = bc
    logs = seen.get('logs', [])
    bad['d_restore_log'] = ([] if len(logs) == 1 and logs[0] not in f['logs']
                            else [f'log devices {" ".join(logs) or "none"}, want one of its own'])
    return bad, f'{compared} of the {places} members with a place compared'


def judge_browse(f, seen, pool, alt):
    bad = {}
    bad['d_browse_readonly'] = [] if seen['readonly'] == 'on' else [f'readonly={seen["readonly"]}']
    bad['d_browse_live'] = [f'{s} at {mp}' for s, mp, _o in seen['mounts'] if '@' not in s]
    by_mp = {mp: (s, o) for s, mp, o in seen['mounts']}
    bm, bc = [], []
    expected = set()
    for n, (kind, _g) in sorted(f['datasets'].items()):
        place = place_at_t(f, n, None) if kind == 'filesystem' else None
        if place is None:
            continue
        mp = under(alt, place)
        expected.add(mp)
        if mp not in by_mp:
            bm.append(f'{n}@{f["t"]}: nothing at {mp}')
            continue
        s, o = by_mp[mp]
        if seen['guids'].get(s) != f['snapguids'].get(n) or 'ro' not in o:
            bm.append(f'{mp}: {s} ({",".join(o)}), GUID {seen["guids"].get(s)}, want {n}@{f["t"]} '
                      f'{f["snapguids"].get(n)} read-only')
        got = seen['digest'].get(mp)
        if got != f['digest'].get(n, {}):
            bc.append(f'{mp}: {diff(f["digest"].get(n, {}), got or {})}')
    bm += [f'not a member\'s place: {by_mp[mp][0]} at {mp}' for mp in sorted(set(by_mp) - expected)]
    bad['d_browse_mounts'] = bm
    bad['d_browse_content'] = bc
    return bad


def diff(want, got):
    out = []
    for p in sorted(set(want) | set(got)):
        if p not in got:
            out.append(f'{p} missing')
        elif p not in want:
            out.append(f'{p} not at T')
        elif want[p] != got[p]:
            out.append(f'{p} differs')
    return ', '.join(out[:8]) + (f' and {len(out) - 8} more' if len(out) > 8 else '')


def steps(out, names):
    """The `step` lines -> ([(name, start, end)], [what is wrong])."""
    got, bad = [], []
    for ln in out.splitlines():
        p = ln.split()
        if not p or p[0] != 'step':
            continue
        if len(p) != 4 or not p[2].isdigit() or not p[3].isdigit():
            bad.append(f'not a step line: {ln}')
            continue
        got.append((p[1], int(p[2]), int(p[3])))
    if [g[0] for g in got] != list(names):
        bad.append(f'steps {" ".join(g[0] for g in got)}, want {" ".join(names)}')
    last = 0
    for name, a, b in got:
        if a > b or a < last:
            bad.append(f'{name} {a} {b} not after {last}')
        last = b
    return got, bad


def times(got):
    if not got:
        return 'no steps'
    total = (got[-1][2] - got[0][1]) / 1e9
    return f'{total:.2f} s: ' + ', '.join(f'{n} {(b - a) / 1e9:.2f}' for n, a, b in got)


class Node:
    """The stand-in's runs on node B, and what each left."""

    def __init__(self, rdir, name):
        self.tool = os.environ.get('SKZ_NODEB', '')
        self.endpoint = os.environ.get('SKZ_S3_ENDPOINT', '')
        self.bucket = os.environ.get('SKZ_S3_BUCKET', '')
        if not (self.tool and self.endpoint and self.bucket):
            raise RigError('SKZ_NODEB, SKZ_S3_ENDPOINT and SKZ_S3_BUCKET must be set')
        self.rdir = rdir
        self.volume = f'cut-{name}'

    def agent(self, cmd, label, pool, t, extra):
        alt = os.path.join(self.rdir, f'alt-{label}')
        work = os.path.join(self.rdir, f'w-{label}')
        os.makedirs(alt, exist_ok=True)
        os.makedirs(work, exist_ok=True)
        args = [sys.executable, '-I', os.path.join(HERE, 'restore_agent.py'), cmd, '--nodeb', self.tool,
                '--endpoint', self.endpoint, '--bucket', self.bucket, '--volume', self.volume,
                '--snapshot', t, '--pool', pool, '--altroot', alt, '--work', work] + extra
        rc, out, err = run(args, 1800)
        for ext, text in (('out', out), ('err', err), ('rc', f'{rc}\n')):
            with open(os.path.join(self.rdir, f'{label}.{ext}'), 'w') as fh:
                fh.write(text)
        return rc, out, err, alt, work

    def clean(self, pool, work):
        rc, out, err = run([sys.executable, '-I', os.path.join(HERE, 'restore_agent.py'), 'clean',
                            '--pool', pool, '--work', work], 900)
        if rc:
            raise RigError(f'cleaning {pool} failed: {flat(err or out)[-300:]}')

    def seen_restore(self, pool, alt):
        if run(['zpool', 'list', '-H', pool], 60)[0]:
            return {'datasets': [], 'snapshots': [], 'holds': [], 'local': {}, 'mounts': [], 'digest': {},
                    'logs': []}
        s = {}
        s['datasets'] = must(['zfs', 'list', '-H', '-o', 'name', '-t', 'filesystem,volume', '-r', pool]).split()
        s['snapshots'] = must(['zfs', 'list', '-H', '-o', 'name', '-t', 'snapshot', '-r', pool]).split()
        s['holds'] = []
        if s['snapshots']:
            for ln in must(['zfs', 'holds', '-H'] + s['snapshots']).splitlines():
                p = ln.split('\t')
                if len(p) >= 2:
                    s['holds'].append((p[0], p[1]))
        s['local'] = {}
        out = must(['zfs', 'get', '-r', '-H', '-p', '-s', 'local', '-t', 'filesystem,volume',
                    '-o', 'name,property,value', 'all', pool])
        for n, k, v in tsv(out, 3):
            s['local'].setdefault(n, {})[k] = restore_agent.strip_altroot(v, alt) if k == 'mountpoint' else v
        # Every mount of the pool, snapshots too: one that is not a
        # member is a line's to see.
        s['mounts'] = restore_agent.zfs_mounts(pool)
        s['digest'] = {src: digest_dir(mp) for src, mp, _o in s['mounts'] if '@' not in src}
        s['logs'] = restore_agent.log_devices(must(['zpool', 'status', '-g', pool]))
        return s

    def seen_browse(self, pool):
        if run(['zpool', 'list', '-H', pool], 60)[0]:
            return {'readonly': 'not imported', 'mounts': [], 'guids': {}, 'digest': {}}
        s = {'readonly': must(['zpool', 'get', '-H', '-o', 'value', 'readonly', pool]).strip()}
        s['mounts'] = restore_agent.zfs_mounts(pool)
        s['guids'] = {}
        for src, _mp, _o in s['mounts']:
            s['guids'][src] = int(must(['zfs', 'get', '-H', '-p', '-o', 'value', 'guid', src]).strip())
        s['digest'] = {mp: digest_dir(mp) for _s, mp, _o in s['mounts']}
        return s


def main():
    if len(sys.argv) == 4 and sys.argv[1] == 'digest':
        ds, top = sys.argv[2], sys.argv[3]
        for p, h in sorted(digest_dir(top).items()):
            print(f'{ds}\t{p}\t{h}')
        return 0
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    cdir = os.path.join(rdir, 'r')
    t0 = time.monotonic()
    rep = Report(name)
    put, holds = rep.put, rep.holds

    def text_of(fn):
        p = os.path.join(cdir, fn)
        if not os.path.exists(p):
            raise RigError(f'no {fn}')
        with open(p, errors='replace') as fh:
            return fh.read()

    try:
        if name != 'rlater':
            raise RigError(f'not a restore course: {name}')
        for line in course_lines(read_verdicts(os.path.join(cdir, 'verdicts.tsv'))):
            put(*line)
        f = read_t(text_of)
        t = f['t']
        lines_cut, go_on = judge_cut(snaprow_group(text_of('snaprow.txt')), f)
        for line in lines_cut:
            put(*line)
        if not go_on:
            raise RigError('')
        node = Node(cdir, name)

        def go(cmd, label, pool, extra):
            r, out, err, alt, work = node.agent(cmd, label, pool, t, extra)
            try:
                seen = node.seen_restore(pool, alt) if cmd == 'restore' else node.seen_browse(pool)
            finally:
                node.clean(pool, work)
            if cmd == 'restore':
                seen['early'] = mounted_early(out)
            return r, out, err, alt, seen

        r, out, err, alt, seen = go('restore', 'restore', 'skzr', [])
        man_path = os.path.join(cdir, 'w-restore', 'manifest.json')
        if os.path.exists(man_path):
            with open(man_path, 'rb') as fh:
                try:
                    manifest = restore_agent.parse_manifest(fh.read(), t)
                except restore_agent.Refused as e:
                    manifest = None
                    holds('manifest_members', [f'the manifest does not read: {e}'], '', 'ERROR')
            if manifest is not None:
                holds('manifest_members', manifest_members(f, manifest),
                      f'{len(manifest["members"])} members, each @{t} node A\'s by GUID, local properties as at T',
                      'ERROR')
        else:
            holds('manifest_members', ['no manifest: the restore did not resolve snap/' + t], '', 'ERROR')
        holds('d_restore_exit', [] if r == 0 else [f'exit {r}: {flat(err)[-300:]}'], 'exit 0')
        got, bad = steps(out, restore_agent.RESTORE_STEPS)
        holds('d_restore_steps', bad, f'{len(got)} steps in order')
        holds('d_restore_logs_removed', logs_removed(out, f), f'node A\'s {len(f["logs"])} log device(s)')
        judged, note = judge_restore(f, seen, 'skzr', alt)
        for k, b in judged.items():
            holds(k, b, f'as at {t}' + (f': {note}' if k == 'd_restore_content' else ''))
        put('rec_a_restore', 'INFO', f'not judged (a full copy stands in for the clone): {times(got)}')
        put('info_local_accepted', 'INFO', '; '.join(accepted_local(f, seen, 'skzr')) or 'none')
        put('info_mount', 'INFO', mount_fact(out))

        r, out, err, alt, seen = go('browse', 'browse', 'skzb', [])
        holds('d_browse_exit', [] if r == 0 else [f'exit {r}: {flat(err)[-300:]}'], 'exit 0')
        got, bad = steps(out, restore_agent.BROWSE_STEPS)
        holds('d_browse_steps', bad, f'{len(got)} steps in order')
        holds('d_browse_logs_removed', logs_removed(out, f), f'node A\'s {len(f["logs"])} log device(s)')
        for k, b in judge_browse(f, seen, 'skzb', alt).items():
            holds(k, b, f'as at {t}')
        put('rec_a_browse', 'INFO', f'not judged (a full copy stands in for the clone): {times(got)}')
        put('browse_overlay', 'NA', 'no daemon under the clone yet: nothing to overlay')
        put('rec_b', 'NA', 'no cache policy and no lazy fetch yet (M3.1)')
        put('rec_c', 'NA', 'the stand-in rewrites the GUID in the kernel, with the original exported (N4)')
        usage = run(['zfs', 'set'], 60)[2]
        put('info_zfs_set_u', 'INFO', f'zfs set takes -u: {"yes" if zfs_set_u(usage) else "no"} ({flat(usage)[:160]})')

        for i, (key, cmd, extra) in enumerate(CONTROLS):
            pool = f'skzc{i}'
            r, out, err, alt, seen = go(cmd, key, pool, extra)
            judged = judge_restore(f, seen, pool, alt)[0] if cmd == 'restore' else judge_browse(f, seen, pool, alt)
            put(key, *judge_control(key, r, err, judged))
    except RigError as e:
        if str(e):
            put('rig_error', 'ERROR', str(e))
    except Exception as e:  # noqa: BLE001 -- anything else is the rig's too, not a verdict
        put('rig_error', 'ERROR', f'{type(e).__name__}: {e}')
    put('time', 'INFO', f'{time.monotonic() - t0:.0f} s')
    with open(os.path.join(rdir, 'results.tsv'), 'a') as fh:
        fh.write(''.join(ln + '\n' for ln in rep.lines))
    return rep.rc


if __name__ == '__main__':
    sys.exit(main())
