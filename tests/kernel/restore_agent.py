#!/usr/bin/env python3
"""The restore rig's stand-in for `skyzfs-agent restore` and `browse`
(M3, design §5.4 and §9 (d)): on node B, which has only the bucket, it
restores the published snapshot `snap/T` of a volume as a pool of its
own, or shows `T` read-only, from the manifest the agent published with
it. It is a stand-in until the daemon's clone (M3.2), its cache policy
(M3.1) and the offline GUID tool (N4) land; each is swapped in as it
does. What it stands in for, and how:

- the clone is a full copy (`skyzfs-nodeb get`), not a clone that
  fetches what it reads: its time is recorded, not judged;
- the GUID rewrite is done in the kernel, after an import with `-m`
  (`zpool remove` of the missing log device, `zpool reguid`, export),
  where the GUID tool will do it offline before any import. So it needs
  the original pool not imported on the same machine: the rig exports
  node A's pool before it runs. A browse rewrites the GUID too, as
  design §5.4 has it: its copy is the overlay that is never uploaded;
- the properties are set and inherited with the CLI, by the lead's
  ruling on design §5.4 (docs/skyzfs-m3-notes.md, from #200's kernel
  run, where `zfs set mountpoint` and `zfs inherit mountpoint` mounted
  at once): once the members are found each gets `canmount=off`; the
  manifest's local properties are set with `zfs set -u` and the other
  local ones inherited, but quota, refquota, reservation and
  refreservation, which cannot be inherited, are set to `none`, and
  canmount is left to the mount step; after `rollback -r` the mount step
  sets each member's canmount to the manifest's value (`on` where it has
  none), parents first, and mounts with `zfs mount` each member that
  should be mounted and is not: on ZFS 2.4.1 setting canmount=on mounts
  nothing (#200's kernel runs, both images), and `zfs mount` mounts all
  (`fact mounted N by_canmount A explicit B`). Whether anything mounts
  before then is what the rig pins: after each step from the import to
  the rollback, and after each `zfs set` and `zfs inherit`, the
  stand-in looks at the mount table, and before its mount step it names
  every dataset it found mounted and where (`fact mounted_early`). It
  then unmounts them, so that the rest of the restore can be judged.

usage:
  restore_agent.py restore --nodeb TOOL --endpoint URL --bucket B --volume V
                           --snapshot T --pool NAME --altroot DIR --work DIR
                           [--skip STEP]...
  restore_agent.py browse  --nodeb TOOL --endpoint URL --bucket B --volume V
                           --snapshot T --pool NAME --altroot DIR --work DIR
                           [--head]
  restore_agent.py clean   --pool NAME --work DIR

The keys of the store come from the environment (AWS_ACCESS_KEY_ID,
AWS_SECRET_ACCESS_KEY), as node B's tool reads them.

Output, one line each, on standard output:

  step NAME START END   a step, START and END on CLOCK_MONOTONIC in ns
                        (the clock of the daemon's request log and the
                        agent's trace points); the real `skyzfs-agent
                        restore` writes the same lines
  fact KEY VALUE...     what a step found (the row, the members, the
                        datasets renamed and destroyed, the mounts)

The steps of a restore, in order: resolve (snap/T's row and manifest),
clone, rewrite (the log device removed and the pool's GUID changed),
import (`-N -R ALTROOT`, by the new GUID), log (a local log device
added), holds (the agent's holds, tag skyzfs-publish, released on
every snapshot), members (each member found by the GUID of its @T; a
hold of another tag that the restore would have to destroy refuses
it), aside (every member but the root renamed to a name of the
restore's own, deepest first), destroys (every dataset that is not a
member), renames (the members back to their names at T, parents
first), properties (the manifest's local properties set, and the local
ones it lacks inherited), rollback (`zfs rollback -r` to @T), mount. A
browse: resolve, clone, rewrite, import (read-only, `-N`, by the new
GUID), mount (each member's @T read-only at its place at T, the live
datasets never mounted). A member whose @T is not in the cut (its
dataset destroyed between T and the cut) is left out and named (`fact
members_missing`), as design §5.4 says; the root's is required.

The pool takes the name --pool; the manifest's names have the
manifest's pool name, which the restore maps to it (a clone beside its
original needs another name). A browse mounts at the places the
datasets had on node A at T, under the altroot.

For the rig's controls only: `--skip STEP` leaves a step of a restore
out (its line is not written), `--mount-early` mounts the root right
after the import, `--unguarded` leaves the ruling's guards out of a
restore (no canmount=off at the members step, no -u on the properties'
sets), and `--head` mounts the live datasets of a browse and not their
@T. None is the real agent's.

Exit: 0 done; 1 refused (no such snapshot published, a manifest that
does not match its row or does not read, the root's @T not on the
root, a hold of another tag where the restore destroys, a place
outside the altroot); 2 an error (a command that failed, a usage
error, any other error of the system). The pool is left as it is at
the end of the failed step; `clean` exports it and lets the copy go.
"""

import json
import os
import subprocess
import sys
import time

HOLD_TAG = 'skyzfs-publish'
FORMAT = 'skyzfs-manifest'
ASIDE = 'skz-restore-'
RESTORE_STEPS = ('resolve', 'clone', 'rewrite', 'import', 'log', 'holds', 'members', 'aside', 'destroys',
                 'renames', 'properties', 'rollback', 'mount')
BROWSE_STEPS = ('resolve', 'clone', 'rewrite', 'import', 'mount')
# The steps a control may leave out: the rest are what the others stand
# on (destroys stands on aside: a member beneath a dataset made after T
# would go with it).
SKIPPABLE = ('destroys', 'renames', 'properties', 'rollback')
LOG_MB = 64
MOUNTS = '/proc/self/mounts'


class Refused(Exception):
    """A premise of the restore does not hold: exit 1."""


class Failed(Exception):
    """A command failed, or the rig's own: exit 2."""


def emit(line):
    sys.stdout.write(line + '\n')
    sys.stdout.flush()


def fact(key, *values):
    emit(' '.join(['fact', key] + [clean_word(str(v)) for v in values]))


def clean_word(s):
    """One word of a fact line: no white space inside."""
    return '_'.join(s.split()) if s else '-'


def run(cmd, timeout=300):
    try:
        p = subprocess.run(cmd, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                           timeout=timeout, check=False)
    except subprocess.TimeoutExpired:
        raise Failed(f'{" ".join(cmd)}: no end in {timeout} s')
    except OSError as e:
        raise Failed(f'{" ".join(cmd)}: {e}')
    return p.returncode, p.stdout, p.stderr


def must(cmd, timeout=300):
    rc, out, err = run(cmd, timeout)
    if rc:
        raise Failed(f'{" ".join(cmd)}: exit {rc}: {(err or out).strip()[-300:]}')
    return out


# The manifest (crates/skyzfs-agent/src/manifest.rs, version 1).

def local_value(key, v):
    """A local property's value as text: a JSON string, or the hex form.
    The CLI sets text only: a value that is not UTF-8 is refused."""
    if isinstance(v, str):
        return v
    if isinstance(v, dict) and set(v) == {'encoding', 'value'} and v['encoding'] == 'hex':
        try:
            return bytes.fromhex(v['value']).decode('utf-8')
        except (ValueError, UnicodeDecodeError):
            raise Refused(f'the local property {key} is not UTF-8: zfs set cannot write it')
    raise Refused(f'the local property {key} has no form a manifest gives')


def parse_manifest(data, snapshot):
    """Bytes -> the manifest as a dict: pool, pool_guid, createtxg, members
    [(name, type, guid, snapshot_guid, {prop: text})], root first."""
    try:
        m = json.loads(data)
    except (ValueError, UnicodeDecodeError) as e:
        raise Refused(f'the manifest is not JSON: {e}')
    if not isinstance(m, dict) or m.get('format') != FORMAT:
        raise Refused('not a manifest of SkyZFS')
    if m.get('version') != 1:
        raise Refused(f'manifest version {m.get("version")}: the stand-in reads 1')
    if m.get('snapshot') != snapshot:
        raise Refused(f'the manifest is of {m.get("snapshot")!r}, not {snapshot!r}')
    try:
        pool = m['pool']
        pool_guid, createtxg = int(m['pool_guid']), int(m['createtxg'])
        if not isinstance(pool, str) or not isinstance(m['members'], list):
            raise TypeError('pool is not text, or members not a list')
    except (KeyError, TypeError, ValueError) as e:
        raise Refused(f'the manifest does not read: {e!r}')
    members = []
    for x in m['members']:
        try:
            local = {k: local_value(k, v) for k, v in x['local'].items()}
            if not isinstance(x['name'], str) or not isinstance(x['type'], str):
                raise TypeError('name or type is not text')
            members.append((x['name'], x['type'], int(x['guid']), int(x['snapshot_guid']), local))
        except (KeyError, TypeError, ValueError, AttributeError) as e:
            raise Refused(f'a member of the manifest does not read: {e!r}')
    if not members or members[0][0] != pool:
        raise Refused('the manifest\'s first member is not its pool\'s root')
    return {'pool': pool, 'pool_guid': pool_guid, 'createtxg': createtxg, 'members': members}


def mapped(name, old, new):
    """A manifest name, of pool `old`, as a name in pool `new`."""
    if name == old:
        return new
    if not name.startswith(old + '/'):
        raise Refused(f'{name} is not of the pool {old}')
    return new + name[len(old):]


def places(members, root_name):
    """{manifest name: the place it mounts at T, or None}: a local
    mountpoint, else the parent's place and the last component; the
    root's default is /ROOT_NAME (the pool's name where it is imported).
    none and legacy mount nowhere, nor do their descendants by
    inheritance; canmount=off or noauto mounts nowhere but passes its
    place on."""
    out, passed = {}, {}
    for name, kind, _g, _s, local in members:
        if kind != 'filesystem':
            out[name] = None
            continue
        if 'mountpoint' in local:
            p = local['mountpoint']
        elif '/' not in name:
            p = '/' + root_name
        else:
            parent = name.rsplit('/', 1)[0]
            pp = passed.get(parent)
            p = None if pp in (None, 'none', 'legacy') else pp.rstrip('/') + '/' + name.rsplit('/', 1)[1]
        passed[name] = p
        mounts = p not in (None, 'none', 'legacy') and local.get('canmount', 'on') == 'on'
        out[name] = p if mounts else None
    return out


def aside_plan(current, root):
    """[(from, to)]: every member's current name but the root's, deepest
    first, to a name of the restore's own beneath the root."""
    names = sorted((c for c in current if c != root), key=lambda c: (-c.count('/'), c))
    return [(c, f'{root}/{ASIDE}{i + 1}') for i, c in enumerate(names)]


def destroy_plan(datasets, keep):
    """The datasets that are not kept, shallowest first, none beneath
    another of them (`zfs destroy -r` takes those)."""
    gone = sorted((d for d in datasets if d not in keep), key=lambda d: (d.count('/'), d))
    out = []
    for d in gone:
        if not any(d.startswith(g + '/') for g in out):
            out.append(d)
    return out


# Local properties `zfs inherit` refuses: one the manifest lacks is set
# to none. canmount is refused too; the mount step sets it.
NOT_INHERITED = ('quota', 'refquota', 'refreservation', 'reservation')


def property_plan(want, have):
    """(set [(prop, value)], inherit [prop]): the manifest's local
    properties that differ, and the local ones it lacks; of those, the
    ones that cannot be inherited are set to none. canmount is the mount
    step's."""
    want = {k: v for k, v in want.items() if k != 'canmount'}
    have = {k: v for k, v in have.items() if k != 'canmount'}
    sets = [(k, v) for k, v in sorted(want.items()) if have.get(k) != v]
    sets += [(k, 'none') for k in sorted(have) if k not in want and k in NOT_INHERITED]
    inherit = sorted(k for k in have if k not in want and k not in NOT_INHERITED)
    return sets, inherit


def under(alt, place):
    """PLACE (an absolute mountpoint as stored) under the altroot ALT;
    one that is not absolute, or leaves it (a `..` in a manifest's
    value), is refused."""
    if not place.startswith('/'):
        raise Refused(f'the place {place!r} is not an absolute mountpoint')
    root = os.path.normpath(alt)
    p = os.path.normpath(os.path.join(root, place.lstrip('/')))
    if p != root and not p.startswith(root.rstrip('/') + '/'):
        raise Refused(f'the place {place!r} is not under the altroot {alt}')
    return p


def blocking_holds(others, snaps, found):
    """The holds of another tag ([(snapshot, tag)]) on a snapshot the
    restore destroys: any of a dataset that is not a member, and a
    member's later than its @T (`zfs rollback -r` destroys those).
    snaps: [(snapshot, guid, createtxg)]; found: [(name, dataset, @T)].
    A held snapshot not in SNAPS blocks: what it is is not known."""
    txg = {s: t for s, _g, t in snaps}
    keep = {c: txg.get(s) for _n, c, s in found}
    out = []
    for s, tag in others:
        ds = s.split('@', 1)[0]
        if ds not in keep or keep[ds] is None or s not in txg or txg[s] > keep[ds]:
            out.append(f'{s}:{tag}')
    return out


def strip_altroot(value, altroot):
    """A mountpoint as zfs get gives it under an altroot, as stored."""
    alt = altroot.rstrip('/')
    if alt and value.startswith(alt + '/'):
        return value[len(alt):]
    if alt and value == alt:
        return '/'
    return value


def parse_snaprow(out):
    """skyzfs-nodeb snap-row's output -> {'ref':..., 'row': [fields], 'manifest': [fields]}."""
    seen = {}
    for ln in out.splitlines():
        f = ln.split('\t')
        if f and f[0] in ('ref', 'snaprow', 'manifest'):
            seen[f[0]] = f[1:]
    return seen


class Stand:
    def __init__(self, a):
        self.a = a
        self.work = a['work']
        self.dev = os.path.join(self.work, 'dev')
        self.image = os.path.join(self.work, 'clone.img')
        self.loop_file = os.path.join(self.work, 'loop')
        self.log_image = os.path.join(self.work, 'log.img')
        self.log_loop_file = os.path.join(self.work, 'log-loop')
        self.skip = set(a.get('skip', ()))
        self.others = []
        self.early, self.seen_early = [], set()

    def step(self, name, fn):
        if name in self.skip:
            return None
        t0 = time.monotonic_ns()
        r = fn()
        emit(f'step {name} {t0} {time.monotonic_ns()}')
        return r

    def look(self, where):
        """What of the pool is mounted now, kept with where it was first
        seen (design §5.4: nothing before the mount step)."""
        for src, _mp, _o in zfs_mounts(self.a['pool']):
            if src not in self.seen_early:
                self.seen_early.add(src)
                self.early.append(f'{src}={where}')

    def nodeb(self, cmd, *args, timeout=600):
        a = self.a
        return run([a['nodeb'], cmd, '--endpoint', a['endpoint'], '--bucket', a['bucket'],
                    '--volume', a['volume']] + list(args), timeout)

    def resolve(self):
        t = self.a['snapshot']
        path = os.path.join(self.work, 'manifest.json')
        rc, out, err = self.nodeb('snap-row', '--snapshot', t, '--out', path)
        if rc:
            raise Failed(f'skyzfs-nodeb snap-row: exit {rc}: {(err or out).strip()[-300:]}')
        s = parse_snaprow(out)
        if s.get('ref', ['none'])[0] == 'none':
            raise Refused(f'no snap/{t}')
        row = s.get('snaprow', ['none'])
        if row[0] in ('none', 'unreadable') or len(row) != 7:
            raise Refused(f'snap/{t} has no row that reads: {" ".join(row)}')
        man = s.get('manifest', ['none'])
        if man[-1] != 'matches':
            raise Refused(f'the manifest of snap/{t} is not its row\'s: {" ".join(man)}')
        fact('ref', *s['ref'])
        fact('row', *row)
        with open(path, 'rb') as f:
            m = parse_manifest(f.read(), t)
        fact('manifest', m['pool'], m['pool_guid'], m['createtxg'], len(m['members']))
        return m

    def clone(self):
        os.makedirs(self.dev, exist_ok=True)
        rc, out, err = self.nodeb('get', '--ref', 'snap/' + self.a['snapshot'], '--out', self.image)
        if rc == 3:
            raise Refused(f'no snap/{self.a["snapshot"]} to get')
        if rc:
            raise Failed(f'skyzfs-nodeb get: exit {rc}: {(err or out).strip()[-300:]}')
        loop = must(['losetup', '--find', '--show', self.image]).strip()
        with open(self.loop_file, 'w') as f:
            f.write(loop + '\n')
        link = os.path.join(self.dev, os.path.basename(loop))
        if os.path.lexists(link):
            os.unlink(link)
        os.symlink(loop, link)
        fact('clone', 'copy', os.path.getsize(self.image), loop)

    def import_args(self):
        return ['zpool', 'import', '-d', self.dev, '-o', 'cachefile=none']

    def rewrite(self, m):
        """Stands in for the offline GUID tool: import under the new name
        with -m, remove the missing log device, reguid, export."""
        pool = self.a['pool']
        must(self.import_args() + ['-N', '-m', '-f', str(m['pool_guid']), pool], 600)
        logs = log_devices(must(['zpool', 'status', '-g', pool]))
        for g in logs:
            must(['zpool', 'remove', pool, g])
        fact('logs_removed', len(logs), *logs)
        must(['zpool', 'reguid', pool])
        guid = must(['zpool', 'get', '-Hp', '-o', 'value', 'guid', pool]).strip()
        must(['zpool', 'export', pool], 600)
        fact('pool_guid', m['pool_guid'], guid)
        return guid

    def import_rw(self, guid):
        must(self.import_args() + ['-N', '-R', self.a['altroot'], guid, self.a['pool']], 600)

    def import_ro(self, guid):
        must(self.import_args() + ['-o', 'readonly=on', '-N', '-f', '-R', self.a['altroot'],
                                   guid, self.a['pool']], 600)

    def add_log(self):
        """A local log device, as design §5.4's restore adds after the
        import: a file of the restore's own on a loop device."""
        with open(self.log_image, 'wb') as fh:
            fh.truncate(LOG_MB << 20)
        loop = must(['losetup', '--find', '--show', self.log_image]).strip()
        with open(self.log_loop_file, 'w') as fh:
            fh.write(loop + '\n')
        must(['zpool', 'add', '-f', self.a['pool'], 'log', loop])
        fact('log_added', loop)

    def snapshots(self):
        """[(snapshot name, guid, createtxg)] of the pool."""
        out = must(['zfs', 'list', '-H', '-p', '-t', 'snapshot', '-o', 'name,guid,createtxg', '-r',
                    self.a['pool']])
        return [(n, int(g), int(t)) for n, g, t in (ln.split('\t') for ln in out.splitlines() if ln)]

    def holds(self):
        """The agent's holds released; the others kept, for members() to
        judge (a hold on @T or before it blocks nothing)."""
        names = [n for n, _g, _t in self.snapshots()]
        mine, others = [], []
        for i in range(0, len(names), 200):
            out = must(['zfs', 'holds', '-H'] + names[i:i + 200])
            for ln in out.splitlines():
                f = ln.split('\t')
                if len(f) >= 2:
                    (mine if f[1] == HOLD_TAG else others).append((f[0], f[1]))
        for s, _tag in mine:
            must(['zfs', 'release', HOLD_TAG, s])
        fact('holds_released', len(mine))
        fact('holds_other', len(others), *[f'{s}:{tag}' for s, tag in others])
        self.others = others

    def members(self, m):
        """[(manifest name, current dataset, current snapshot)] of the
        members whose @T the cut holds."""
        snaps = self.snapshots()
        by_guid = {g: n for n, g, _t in snaps}
        out, missing = [], []
        for name, _kind, _g, sguid, _l in m['members']:
            s = by_guid.get(sguid)
            if s is None:
                missing.append(name)
                continue
            out.append((name, s.split('@', 1)[0], s))
        root = mapped(m['pool'], m['pool'], self.a['pool'])
        if not out or out[0][0] != m['pool'] or out[0][1] != root:
            where = out[0][1] if out and out[0][0] == m['pool'] else 'no dataset'
            raise Refused(f'the root\'s @{self.a["snapshot"]} is on {where}, not {root}')
        moved = [f'{n}:{c}' for n, c, _ in out if mapped(n, m['pool'], self.a['pool']) != c]
        fact('members', len(out), 'moved', len(moved), *moved)
        fact('members_missing', len(missing), *missing)
        if self.a['cmd'] == 'restore':
            # A member is renamed back beneath its parent at T: a parent
            # that is left out leaves it nowhere to go.
            orphans = [f'{n}:{p}' for n, _c, _s in out for p in missing if n.startswith(p + '/')]
            if orphans:
                raise Refused(f'members whose parent at T has no @T in the cut: {" ".join(orphans)}')
            blocked = blocking_holds(self.others, snaps, out)
            if blocked:
                raise Refused(f'holds of another tag on what the restore destroys: {" ".join(blocked)}')
            # Nothing mounts from here to the mount step (the ruling on
            # design §5.4): the mount step sets canmount back.
            kinds = {n: k for n, k, _g, _s, _l in m['members']}
            off = [] if self.a.get('unguarded') else [c for n, c, _s in out if kinds[n] == 'filesystem']
            for c in off:
                must(['zfs', 'set', 'canmount=off', c])
            fact('canmount_off', len(off))
        return out

    def datasets(self):
        out = must(['zfs', 'list', '-H', '-o', 'name', '-t', 'filesystem,volume', '-r', self.a['pool']])
        return [ln for ln in out.splitlines() if ln]

    def aside(self, found):
        have = set(self.datasets())
        plan = aside_plan([c for _, c, _ in found], self.a['pool'])
        k = len(plan)
        where = {}
        for src, dst in plan:
            while dst in have:
                k += 1
                dst = f'{self.a["pool"]}/{ASIDE}{k}'
            must(['zfs', 'rename', '-u', src, dst])
            have.add(dst)
            where[src] = dst
        fact('aside', len(plan))
        # Renaming deepest first moves no member after its rename.
        return [(n, where.get(c, c)) for n, c, _ in found]

    def destroys(self, at):
        keep = {c for _, c in at}
        plan = destroy_plan(self.datasets(), keep)
        for d in plan:
            must(['zfs', 'destroy', '-r', d], 600)
        fact('destroyed', len(plan), *plan)

    def renames(self, m, at):
        out, n = [], 0
        for name, cur in sorted(at, key=lambda x: x[0]):
            want = mapped(name, m['pool'], self.a['pool'])
            if cur != want:
                must(['zfs', 'rename', '-u', cur, want])
                n += 1
            out.append((name, want))
        fact('renamed', n)
        return out

    def local(self, ds):
        out = must(['zfs', 'get', '-H', '-p', '-s', 'local', '-o', 'property,value', 'all', ds])
        have = {}
        for ln in out.splitlines():
            k, _, v = ln.partition('\t')
            if k:
                have[k] = strip_altroot(v, self.a['altroot']) if k == 'mountpoint' else v
        return have

    def properties(self, m, at):
        local = {n: l for n, _k, _g, _s, l in m['members']}
        nset = ninh = 0
        u = [] if self.a.get('unguarded') else ['-u']
        for name, ds in at:
            sets, inherit = property_plan(local[name], self.local(ds))
            for k, v in sets:
                must(['zfs', 'set'] + u + [f'{k}={v}', ds])
                self.look(f'set:{k}:{ds}')
            for k in inherit:
                must(['zfs', 'inherit', k, ds])
                self.look(f'inherit:{k}:{ds}')
            nset += len(sets)
            ninh += len(inherit)
        fact('properties', 'set', nset, 'inherited', ninh)
        self.unmount_early()

    def unmount_early(self):
        """What is mounted before the rollback unmounted (the stand-in's
        own, so that the rest can be judged: mounted_early names it)."""
        up = zfs_mounts(self.a['pool'])
        for src, mp, _o in up:
            # zfs unmount refuses a snapshot's mount: umount takes both.
            must(['umount', mp] if '@' in src else ['zfs', 'unmount', src])
        fact('unmounted_early', len(up), *[src for src, _mp, _o in up])

    def rollback(self, at, snaps):
        for (name, ds) in at:
            must(['zfs', 'rollback', '-r', f'{ds}@{snaps[name]}'], 600)
        fact('rolled_back', len(at))

    def mount(self, m, at):
        """Each member's canmount set to the manifest's value (on where
        it has none), parents first; each that should be mounted and is
        not is mounted with `zfs mount` (on ZFS 2.4.1, all of them:
        canmount=on mounts nothing)."""
        want = {n: l.get('canmount', 'on') for n, k, _g, _s, l in m['members'] if k == 'filesystem'}
        todo = []
        for name, ds in at:
            if name not in want:
                continue
            got = dict(ln.split('\t', 1) for ln in must(['zfs', 'get', '-H', '-o', 'property,value',
                                                          'mountpoint', ds]).splitlines()
                       if '\t' in ln)
            mp = got.get('mountpoint', '-')
            mounts = want[name] == 'on' and mp.startswith('/')
            todo.append((mounts, mp, ds, want[name]))
        # Those that do not mount first, then the shallowest place first
        # (a parent's before its children's): none mounts over another's.
        todo.sort(key=lambda x: (x[0], x[1].rstrip('/').count('/') if x[0] else 0, x[1], x[2]))
        by_cm = explicit = 0
        for mounts, _mp, ds, cm in todo:
            must(['zfs', 'set', f'canmount={cm}', ds])
            if not mounts:
                continue
            if ds in {src for src, _p, _o in zfs_mounts(self.a['pool'])}:
                by_cm += 1
            else:
                must(['zfs', 'mount', ds])
                explicit += 1
        fact('mounted', by_cm + explicit, 'by_canmount', by_cm, 'explicit', explicit)

    def browse_mount(self, m, found):
        where = places(m['members'], m['pool'])
        cur = {n: (c, s) for n, c, s in found}
        n = 0
        for name in sorted((x for x in where if where[x] and x in cur),
                           key=lambda x: (where[x].rstrip('/').count('/'), x)):
            c, s = cur[name]
            target = under(self.a['altroot'], where[name])
            try:
                os.makedirs(target, exist_ok=True)
            except OSError as e:
                if not self.a.get('head'):
                    raise Failed(f'no place for {name} at {target}: {e}')
                # The control: the live parent, mounted read-only, need
                # not have the directory it had at T.
                fact('browse_unplaced', name, target)
                continue
            # A live dataset whose mountpoint is not legacy mounts
            # through mount(8) only with zfsutil.
            src, opts = (c, 'ro,zfsutil') if self.a.get('head') else (s, 'ro')
            must(['mount', '-t', 'zfs', '-o', opts, src, target])
            fact('browse_mount', name, src, where[name])
            n += 1
        fact('mounted', n)

    def restore(self):
        m = self.step('resolve', self.resolve)
        self.step('clone', self.clone)
        guid = self.step('rewrite', lambda: self.rewrite(m))
        self.step('import', lambda: self.import_rw(guid))
        if self.a.get('mount_early'):
            must(['zfs', 'mount', self.a['pool']])
        self.look('import')
        self.step('log', self.add_log)
        self.look('log')
        self.step('holds', self.holds)
        self.look('holds')
        found = self.step('members', lambda: self.members(m))
        self.look('members')
        snaps = {n: s.split('@', 1)[1] for n, _c, s in found}
        at = [(n, c) for n, c, _ in found]
        r = self.step('aside', lambda: self.aside(found))
        at = r if r is not None else at
        self.look('aside')
        self.step('destroys', lambda: self.destroys(at))
        self.look('destroys')
        r = self.step('renames', lambda: self.renames(m, at))
        at = r if r is not None else at
        self.look('renames')
        self.step('properties', lambda: self.properties(m, at))
        self.look('properties')
        if 'properties' in self.skip:
            self.unmount_early()
        self.step('rollback', lambda: self.rollback(at, snaps))
        self.look('rollback')
        fact('mounted_early', len(self.early), *self.early)
        self.step('mount', lambda: self.mount(m, at))

    def browse(self):
        m = self.step('resolve', self.resolve)
        self.step('clone', self.clone)
        guid = self.step('rewrite', lambda: self.rewrite(m))
        self.step('import', lambda: self.import_ro(guid))
        found = self.members(m)
        self.step('mount', lambda: self.browse_mount(m, found))

    def clean(self):
        """The pool exported, then the loops, their links in dev/ and
        the files let go, also when the export fails (its error is then
        the result). A link left to a block device is an entry the run's
        artifact cannot hold."""
        pool = self.a['pool']
        try:
            rc, _o, _e = run(['zpool', 'list', '-H', '-o', 'name', pool], 60)
            if rc == 0:
                # A browse's mounts are not the pool's own: unmounted first.
                for _src, mp, _o in zfs_mounts(pool):
                    run(['umount', mp], 120)
                must(['zpool', 'export', '-f', pool], 600)
        finally:
            for lf, img in ((self.loop_file, self.image), (self.log_loop_file, self.log_image)):
                if os.path.exists(lf):
                    with open(lf) as f:
                        loop = f.read().strip()
                    run(['losetup', '-d', loop], 60)
                    os.unlink(lf)
                if os.path.exists(img):
                    os.unlink(img)
            if os.path.isdir(self.dev):
                for name in os.listdir(self.dev):
                    if os.path.islink(os.path.join(self.dev, name)):
                        os.unlink(os.path.join(self.dev, name))


def log_devices(status):
    """`zpool status -g`'s top-level vdevs under `logs`, as `zpool
    remove` takes them: a leaf's GUID, or a mirror's GUID or `mirror-N`
    (not its children: removing it removes them)."""
    out, inside, depth, top = [], False, 0, None
    for ln in status.expandtabs(8).splitlines():
        s = ln.strip()
        if not s:
            continue
        indent = len(ln) - len(ln.lstrip())
        word = s.split()[0]
        if word == 'logs':
            inside, depth, top = True, indent, None
            continue
        if inside:
            if indent <= depth:
                inside = False
                continue
            if top is None:
                top = indent
            if indent == top:
                out.append(word)
    return out


def zfs_mounts(pool):
    """[(source, mount point, [options])] of a pool's datasets and
    snapshots in the mount table, deepest mount point first."""
    out = []
    with open(MOUNTS) as f:
        for ln in f:
            p = ln.split()
            if len(p) >= 4 and p[2] == 'zfs' and (p[0] == pool or p[0].startswith(pool + '/')
                                                  or p[0].startswith(pool + '@')):
                out.append((p[0], p[1].replace('\\040', ' '), p[3].split(',')))
    return sorted(out, key=lambda x: (-x[1].rstrip('/').count('/'), x[1]))


def parse(argv):
    if not argv or argv[0] not in ('restore', 'browse', 'clean'):
        raise ValueError('a command: restore, browse or clean')
    cmd = argv[0]
    a = {'cmd': cmd, 'skip': []}
    want = {'clean': ('pool', 'work')}.get(cmd, ('nodeb', 'endpoint', 'bucket', 'volume', 'snapshot',
                                                 'pool', 'altroot', 'work'))
    i = 1
    while i < len(argv):
        k = argv[i]
        if k == '--head' and cmd == 'browse':
            a['head'] = True
            i += 1
            continue
        if k in ('--mount-early', '--unguarded') and cmd == 'restore':
            a[k[2:].replace('-', '_')] = True
            i += 1
            continue
        if not k.startswith('--') or i + 1 >= len(argv):
            raise ValueError(f'not an option: {k}')
        key, v = k[2:], argv[i + 1]
        if key == 'skip' and cmd == 'restore':
            if v not in SKIPPABLE:
                raise ValueError(f'--skip takes one of {" ".join(SKIPPABLE)}, not {v}')
            a['skip'].append(v)
        elif key in want and key not in a:
            a[key] = v
        else:
            raise ValueError(f'not an option of {cmd}: {k}')
        i += 2
    missing = [k for k in want if k not in a]
    if missing:
        raise ValueError('missing: ' + ' '.join('--' + k for k in missing))
    return a


def main(argv):
    try:
        a = parse(argv)
    except ValueError as e:
        print(f'restore_agent: {e}\n{__doc__}', file=sys.stderr)
        return 2
    s = Stand(a)
    try:
        if a['cmd'] == 'restore':
            s.restore()
        elif a['cmd'] == 'browse':
            s.browse()
        else:
            s.clean()
    except Refused as e:
        print(f'refused: {e}', file=sys.stderr)
        return 1
    except Failed as e:
        print(f'error: {e}', file=sys.stderr)
        return 2
    except OSError as e:
        print(f'error: {e!r}', file=sys.stderr)
        return 2
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
