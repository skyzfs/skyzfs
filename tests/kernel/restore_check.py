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

- premise_later_cut: snap/T's row names a cut at or past the group of
  the newer snapshot taken after the changes, so the cut holds them all
  (else the course did not test (d): exit 2);
- manifest_members: the manifest's members are node A's datasets at T,
  by the GUIDs of their @T (a verdict on the agent's publish);
- a restore, under another pool name and an altroot, and its lines
  d_restore_exit, d_restore_steps (the `step` lines, in order, on one
  clock), d_restore_names (the datasets are the members, by their names
  at T: none renamed, moved or made after T), d_restore_snapshots (each
  member's @T and nothing else: the newer snapshot rolled back),
  d_restore_holds (no hold left), d_restore_local (each member's local
  properties are its local properties at T, mountpoints as stored),
  d_restore_mounts (each member mounted at its place at T under the
  altroot), d_restore_content (each member's files are its files at T);
- a browse, read-only, and its lines d_browse_exit, d_browse_steps,
  d_browse_readonly, d_browse_live (no live dataset mounted),
  d_browse_mounts (each member's @T, by GUID, mounted read-only at its
  place at T) and d_browse_content;
- the controls, each of which a line above must catch: a restore with
  no rollback (ctl_rollback), no destroys (ctl_destroys), no renames
  back (ctl_renames), no properties (ctl_properties), and a browse of
  the live datasets (ctl_head). One not caught is a FAILED line: the
  check would not see what it names;
- recorded and not judged: rec_a_restore and rec_a_browse (the steps'
  times; the clone is a full copy, criterion (a) needs the daemon's
  clone), rec_b (NA: no cache policy and no lazy fetch yet), rec_c (NA:
  the stand-in rewrites the GUID in the kernel, with the original
  exported), browse_overlay (NA until a daemon is under the clone).

Exit: 0 when every line holds, 1 when a line is FAILED (a verdict on
the publish, the cut or the restore), 2 for the rig's own error (an
ERROR line).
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
            ('ctl_head', 'browse', ['--head']))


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
    system (a child dataset's mount, or a snapshot's, is not walked)."""
    os.chdir(top)  # a snapshot's directory mounts when entered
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
    os.chdir('/')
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
    later = tsv(text_of('later.tsv'), 2)
    if not later:
        raise RigError('no later.tsv')
    f['later_txg'] = int(later[0][1])
    return f


def snaprow_group(text):
    for ln in text.splitlines():
        p = ln.split('\t')
        if p[0] == 'snaprow' and len(p) == 8:
            return int(p[3])
    return None


def manifest_members(f, manifest):
    """The members by their @T's GUID against node A's."""
    bad = []
    want = {n: f['snapguids'].get(n) for n in f['datasets']}
    got = {n: sg for n, _k, _g, sg, _l in manifest['members']}
    for n in sorted(set(want) | set(got)):
        if want.get(n) != got.get(n):
            bad.append(f'{n}: node A {want.get(n)}, manifest {got.get(n)}')
    for n, _k, _g, _sg, local in manifest['members']:
        if n in f['local'] and local != f['local'][n]:
            bad.append(f'{n}: local {sorted(local.items())} in the manifest, node A {sorted(f["local"][n].items())}')
    return bad


def place_at_t(f, name, pool):
    """Where `name` (node A's) mounted at T, as the restored pool `pool`
    mounts it: as at T, but under the pool's own name where the root's
    mountpoint was the default (a browse keeps node A's)."""
    v, src = f['mountpoints'].get(name, ('-', '-'))
    if not v.startswith('/'):
        return None
    root_v, root_src = f['mountpoints'].get(f['pool'], ('-', '-'))
    if pool and root_src == 'default' and src != 'local':
        old = '/' + f['pool']
        if v == old or v.startswith(old + '/'):
            v = '/' + pool + v[len(old):]
    return v


def under(alt, place):
    return os.path.normpath(os.path.join(alt, place.lstrip('/')))


def proc_mounts():
    """[(source, mount point, options)] of the zfs mounts."""
    out = []
    with open('/proc/self/mounts') as fh:
        for ln in fh:
            p = ln.split()
            if len(p) >= 4 and p[2] == 'zfs':
                out.append((p[0], p[1].replace('\\040', ' '), p[3].split(',')))
    return out


def mapped(name, f, pool):
    return restore_agent.mapped(name, f['pool'], pool)


def judge_restore(f, seen, pool, alt):
    """seen -> {line: [what is wrong]} for a restore into pool under alt."""
    bad = {}
    want = {mapped(n, f, pool): n for n in f['datasets']}
    have = set(seen['datasets'])
    bad['d_restore_names'] = ([f'missing {x}' for x in sorted(set(want) - have)]
                              + [f'not a member {x}' for x in sorted(have - set(want))])
    wsnaps = {f'{x}@{f["t"]}' for x in want}
    hs = set(seen['snapshots'])
    bad['d_restore_snapshots'] = ([f'missing {x}' for x in sorted(wsnaps - hs)]
                                  + [f'left {x}' for x in sorted(hs - wsnaps)])
    bad['d_restore_holds'] = [f'{s} {tag}' for s, tag in seen['holds']]
    bl, bm, bc = [], [], []
    mounted = {src: mp for src, mp, _o in seen['mounts']}
    for x, n in sorted(want.items()):
        if x not in have:
            continue
        if seen['local'].get(x, {}) != f['local'].get(n, {}):
            bl.append(f'{x}: {sorted(seen["local"].get(x, {}).items())}, at T {sorted(f["local"].get(n, {}).items())}')
        if f['datasets'][n][0] != 'filesystem':
            continue
        place = place_at_t(f, n, pool)
        if place is None:
            if x in mounted:
                bm.append(f'{x} mounted at {mounted[x]}, at T nowhere')
            continue
        if mounted.get(x) != under(alt, place):
            bm.append(f'{x} at {mounted.get(x)}, want {under(alt, place)}')
            continue
        got = seen['digest'].get(x)
        if got != f['digest'].get(n, {}):
            bc.append(f'{x}: {diff(f["digest"].get(n, {}), got or {})}')
    bad['d_restore_local'] = bl
    bad['d_restore_mounts'] = bm
    bad['d_restore_content'] = bc
    return bad


def judge_browse(f, seen, pool, alt):
    bad = {}
    bad['d_browse_readonly'] = [] if seen['readonly'] == 'on' else [f'readonly={seen["readonly"]}']
    bad['d_browse_live'] = [f'{s} at {mp}' for s, mp, _o in seen['mounts'] if '@' not in s]
    by_mp = {mp: (s, o) for s, mp, o in seen['mounts']}
    bm, bc = [], []
    for n, (kind, _g) in sorted(f['datasets'].items()):
        place = place_at_t(f, n, None) if kind == 'filesystem' else None
        if place is None:
            continue
        mp = under(alt, place)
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
            return {'datasets': [], 'snapshots': [], 'holds': [], 'local': {}, 'mounts': [], 'digest': {}}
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
        mine = set(s['datasets'])
        s['mounts'] = [m for m in proc_mounts() if m[0] in mine]
        s['digest'] = {src: digest_dir(mp) for src, mp, _o in s['mounts']}
        return s

    def seen_browse(self, pool):
        if run(['zpool', 'list', '-H', pool], 60)[0]:
            return {'readonly': 'not imported', 'mounts': [], 'guids': {}, 'digest': {}}
        s = {'readonly': must(['zpool', 'get', '-H', '-o', 'value', 'readonly', pool]).strip()}
        s['mounts'] = [m for m in proc_mounts()
                       if m[0] == pool or m[0].startswith(pool + '/') or m[0].startswith(pool + '@')]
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
    name, rdir = sys.argv[1], sys.argv[2]
    cdir = os.path.join(rdir, 'r')
    t0 = time.monotonic()
    lines = []
    rc = 0

    def put(key, verdict, detail):
        lines.append(f'{key}\t{verdict}\t{flat(detail)}')
        print(f'{name}: {key}: {verdict}: {flat(detail)}', flush=True)

    def holds(key, bad, good):
        nonlocal rc
        if bad:
            rc = max(rc, 1)
            put(key, 'FAILED', '; '.join(bad))
        else:
            put(key, 'ok', good)

    def text_of(fn):
        p = os.path.join(cdir, fn)
        if not os.path.exists(p):
            raise RigError(f'no {fn}')
        with open(p, errors='replace') as fh:
            return fh.read()

    try:
        if name != 'rlater':
            raise RigError(f'not a restore course: {name}')
        f = read_t(text_of)
        t = f['t']
        g = snaprow_group(text_of('snaprow.txt'))
        if g is None or g < f['later_txg']:
            put('premise_later_cut', 'ERROR', f'snap/{t}\'s cut is at group {g}, before the newer snapshot\'s '
                f'{f["later_txg"]}: the course did not publish from a cut later than T')
            raise RigError('premise_later_cut')
        put('premise_later_cut', 'ok', f'snap/{t}\'s cut at group {g}, the changes synced by {f["later_txg"]}')
        node = Node(cdir, name)

        def go(cmd, label, pool, extra):
            r, out, err, alt, work = node.agent(cmd, label, pool, t, extra)
            try:
                seen = node.seen_restore(pool, alt) if cmd == 'restore' else node.seen_browse(pool)
            finally:
                node.clean(pool, work)
            return r, out, err, alt, seen

        r, out, err, alt, seen = go('restore', 'restore', 'skzr', [])
        man_path = os.path.join(cdir, 'w-restore', 'manifest.json')
        if os.path.exists(man_path):
            with open(man_path, 'rb') as fh:
                try:
                    manifest = restore_agent.parse_manifest(fh.read(), t)
                except restore_agent.Refused as e:
                    manifest = None
                    holds('manifest_members', [f'the manifest does not read: {e}'], '')
            if manifest is not None:
                holds('manifest_members', manifest_members(f, manifest),
                      f'{len(manifest["members"])} members, each @{t} node A\'s by GUID, local properties as at T')
        else:
            holds('manifest_members', ['no manifest: the restore did not resolve snap/' + t], '')
        holds('d_restore_exit', [] if r == 0 else [f'exit {r}: {flat(err)[-300:]}'], 'exit 0')
        got, bad = steps(out, restore_agent.RESTORE_STEPS)
        holds('d_restore_steps', bad, f'{len(got)} steps in order')
        for k, b in judge_restore(f, seen, 'skzr', alt).items():
            holds(k, b, f'as at {t}')
        put('rec_a_restore', 'INFO', f'not judged (a full copy stands in for the clone): {times(got)}')

        r, out, err, alt, seen = go('browse', 'browse', 'skzb', [])
        holds('d_browse_exit', [] if r == 0 else [f'exit {r}: {flat(err)[-300:]}'], 'exit 0')
        got, bad = steps(out, restore_agent.BROWSE_STEPS)
        holds('d_browse_steps', bad, f'{len(got)} steps in order')
        for k, b in judge_browse(f, seen, 'skzb', alt).items():
            holds(k, b, f'as at {t}')
        put('rec_a_browse', 'INFO', f'not judged (a full copy stands in for the clone): {times(got)}')
        put('browse_overlay', 'NA', 'no daemon under the clone yet: nothing to overlay')
        put('rec_b', 'NA', 'no cache policy and no lazy fetch yet (M3.1)')
        put('rec_c', 'NA', 'the stand-in rewrites the GUID in the kernel, with the original exported (N4)')

        for i, (key, cmd, extra) in enumerate(CONTROLS):
            pool = f'skzc{i}'
            r, out, err, alt, seen = go(cmd, key, pool, extra)
            judged = judge_restore(f, seen, pool, alt) if cmd == 'restore' else judge_browse(f, seen, pool, alt)
            caught = sorted(k for k, b in judged.items() if b)
            if r != 0:
                put(key, 'ERROR', f'the control did not run: exit {r}: {flat(err)[-300:]}')
                rc = 2 if rc == 0 else rc
            elif caught:
                put(key, 'CAUGHT', f'by {" ".join(caught)}')
            else:
                rc = max(rc, 1)
                put(key, 'FAILED', 'not caught: no line differs')
    except RigError as e:
        if str(e) != 'premise_later_cut':
            put('rig_error', 'ERROR', str(e))
        rc = 2
    except Exception as e:  # noqa: BLE001 -- anything else is the rig's too, not a verdict
        put('rig_error', 'ERROR', f'{type(e).__name__}: {e}')
        rc = 2
    put('time', 'INFO', f'{time.monotonic() - t0:.0f} s')
    with open(os.path.join(rdir, 'results.tsv'), 'a') as fh:
        fh.write(''.join(ln + '\n' for ln in lines))
    return rc


if __name__ == '__main__':
    sys.exit(main())
