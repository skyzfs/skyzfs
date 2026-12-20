#!/usr/bin/env python3
"""The restore rig's check (M3 N2 and M3.5; design §5.4 and §9 (c), (d)):
"restore and browse of snap/t from a cut published later than t show
t's content", by the real `skyzfs-agent restore` and `browse`, on node
A's own machine while node A's pool is imported and written.

Usage: restore_check.py NAME DIR LOG BASE DEV_BYTES [LOG_DEVICE_IMAGE]
       restore_check.py digest DATASET DIR
       restore_check.py points CDIR POOL
       restore_check.py drive CDIR LABEL POINTS_FILE trace|plain -- COMMAND...
       restore_check.py seen restore|browse POOL ALT OUT.json

Called by tests/kernel/cut-record.sh as its CUT_CHECK after the course
rlater (tests/kernel/restore-record.sh, which says what DIR/r holds),
recorded through the daemon with its uploads (CUT_UPLOAD=1). LOG and
BASE are not read. The other forms are the course's:

- `digest`: each regular file beneath DIR on DIR's own file system, as
  `DATASET PATH SHA-256` lines (tab-separated);
- `points`: the points the restore into POOL is paused at (one a line):
  every look of the agent's restore (RESTORE_POINTS) and the `set:K:DS`
  and `inherit:K:DS` of each key K that node A's pool had locally at T
  or has now (CDIR/t-local.tsv, CDIR/now-local.tsv) or of POINT_KEYS,
  and the `space:K:DS` of each K of LIMITS, on each dataset DS
  of POOL that a dataset of node A's at T or now maps to, and on each
  name aside a member can have (POOL/skz-restore-N: the properties and
  rollback steps act there when the renames are skipped). A point the
  agent does not reach never pauses, so the set
  may be larger than the run's; premise_pause_points says whether every
  one it reached paused;
- `drive`: runs COMMAND (the agent's restore or browse) paused at each
  point of POINTS_FILE (`--pause-at`, `--pause-file CDIR/LABEL.pause`);
  at each `paused POINT` line it looks at the mount table (no pool
  command) and then makes the pause file, which lets the agent go on.
  With `trace`, under `strace -I1 -f -ff -yy --pidns-translation -o
  CDIR/LABEL-strace/run`,
  detached once the agent has ended (the serve it leaves running is not
  traced further). Its files: CDIR/LABEL.out, .err, .rc (the exit, or
  `timeout` after DRIVE_LIMIT_S), CDIR/LABEL-looks.jsonl (one look a
  pause, then one at the end, `end`);
- `seen`: what the restored or browsed pool holds, as JSON, for the
  check: the course runs it under a limit before the run's cleanup.

The environment of the check proper: CUT_AGENT (skyzfs-agent built with
its test hooks), CUT_LAUNCHER (skyzfs-reguid-launch), CUT_REGUID (the
GUID tool), CUT_CLONE_SKYZFSD (the skyzfsd the clone is made and served
with), SKZ_S3_ENDPOINT, SKZ_S3_BUCKET and the keys. The volume in object
storage is `cut-NAME`.

The course runs the restore and the browse while node A's pool is
imported and a writer writes to it, and the check reads their files:

- course_PIN: what the course saw the agent or the daemon do wrong
  (DIR/r/verdicts.tsv: a publish that failed or did not end, a publish
  that left no snap/T, a daemon that did not stop 0 on SIGTERM), each an
  ERROR line;
- cut_holds_t: snap/T has a row that reads, and its cut's group is at
  or past T's createtxg; premise_later_cut: the cut's group is at or
  past the group synced after the newer snapshot and its hold, so the
  cut holds every change;
- manifest_members: the manifest the clone wrote (`skyzfsd clone
  --manifest-out`) has as members node A's datasets at T, by the GUIDs
  of their @T, with their types, GUIDs and local properties (node A's
  less ZFS's read-only counts, ZFS_COUNTS, which a manifest need not
  carry; run 47407633034).

These four are the input the restore's verdict needs, and where one
does not hold it is the rig's error (exit 2), not a verdict: the
publish, the cut and the daemon are judged by the agent, cut and publish
rigs. A cut published as T without T breaks design §5.2 and the line
says so; it is still exit 2 here.

- the restore, under another pool name and an altroot, and its lines
  d_restore_exit, d_restore_steps (the `step` lines, in order, on one
  clock), d_restore_names (the datasets are the members, by their names
  at T: none renamed, moved or made after T), d_restore_snapshots (each
  member's @T and nothing else: the newer snapshot rolled back),
  d_restore_holds (no hold left), d_restore_local (each member's local
  properties are its local properties at T, mountpoints as stored; by
  the lead's ruling on design §5.4, a local canmount=on that T lacks,
  which the mount step sets, and none of quota, refquota, reservation
  or refreservation that T lacks, which cannot be inherited, are taken
  as T's and named in info_local_accepted; ZFS's read-only
  filesystem_count and snapshot_count are left out, info_zfs_counts),
  d_restore_received (what was in force as received at T, `zfs get -s
  received`, is so after the restore, with its value, and nothing else
  is: design §5.4 returns it with zfs inherit -S), d_restore_early (nothing of the pool mounted before the mount step:
  design §5.4's "before anything is mounted", from the rig's own looks
  at the mount table while the agent is paused at each of its looks:
  after each step from the import to the rollback, after each space
  limit the members step sets to none, after each `zfs set` and `zfs
  inherit` of the properties step and after each space property the
  rollback step sets; premise_pause_points: every look the
  agent reached paused, the generic ones in their order, and inside
  each step as many of its points as its fact says: the members step's
  set: as `fact space_none N` (each space limit set to none), the
  properties step's set: and inherit: as `fact properties set N
  inherited M`, the rollback step's space: as `fact space_set N` plus
  `fact limits_returned N`),
  d_restore_mounts (each member mounted at its place at T under the
  altroot, and nothing else of the pool mounted), d_restore_content
  (each member's files are its files at T; the line says how many were
  compared), d_restore_logs_removed (the log devices the rewrite removed
  are node A's), d_restore_log (one local log device, not node A's);
- the browse, read-only, and its lines d_browse_exit, d_browse_steps,
  d_browse_logs_removed, d_browse_readonly, d_browse_live (no live
  dataset mounted), d_browse_mounts (each member's @T, by GUID, mounted
  read-only at its place at T, and nothing else) and d_browse_content;
- every run's altroot in one private directory (alts.txt), root's and
  0700 under directories only root can write in, as the agent's bar
  asks (design §5.4);
- the cases after the controls of rec_c, each in a publish of its own
  (CASES). snap/T2: esc holds b, an absolute link to a directory of the
  host, and esc/b's mount point lies beneath it; ein holds c, a
  relative link to its own directory, and ein/c's mount point lies
  beneath it. d_escape_restore and d_escape_browse: the run ended 1
  with the agent's words on esc/b, esc and ein/c had been mounted where
  their places lie with their links followed (ein/c comes before esc/b
  in the mount order) and esc/b not, as the undo's `undo unmount` lines
  say; the run was undone (M3.5b, the lead's Q2: a failure in any step
  is undone): nothing of the pool is mounted or imported after it; the
  restore names what was mounted before it; nothing was made in or
  mounted on the host's directory.
  snap/T3 (esc/b's place a directory again): dd/c's mount point is
  DD/l/../m with l an absolute link to the host's sub. snap/T4 (dd/c's
  set to DD/m): nl/c's is NL/l/nologin/../../x, a missing component
  after a link to the host's sub, then two dots. d_dotdot_restore,
  d_dotdot_browse and d_nologin_restore: the run ended 5 with the
  agent's words on the member's dotted place and on no other member,
  nothing of the pool mounted (a restore's mount step not run), and
  nothing made in or mounted on the host's directory. snap/T5 (nl/c's
  set to NL/x, no dotted mount point): d_head_unplaced, the browse of the
  heads (--head) ends 0, skips hf/c (a file at its place) and hl/c (a
  dangling link) and no other, each for the resolver's own reason
  (HEAD_WHY: `cannot resolve`, not a directory and a dangling link) and
  not the mount's, and mounts dd/c at DD/m;
- the bar (BARS), after the controls: d_bar_restore (the altroot's
  parent 0750) and d_bar_browse (its parent private, the one above 0777
  and not sticky) each end 5 with the agent's words on that directory
  and on nothing else (BAR_WHY) before any step, import, mount or clone;
  d_altroot_link_restore (the altroot's parent a link to a private
  directory) and d_altroot_link_browse (the altroot a link to a private
  directory) end 5 as well, with the agent's words on the link, and
  nothing is made where the link leads;
- the kill courses (M3.5b, tests/kernel/restore_kill.py, after the
  bar): the agent's restore and browse killed (`--kill-at`, test hooks)
  at each of their points and at each step of the undo, and the next
  run in the same work directory, which must undo the record of a run
  killed before its done state and restore, be refused with exit 5 on a
  done one, and leave no pool with the killed run's GUID, and the two
  courses of the window before the record says cloned (k_leak_same: a
  clone made by hand after a kill at record:begun is not deleted by the
  undo and is taken again; k_leak_other: a clone served from another work
  directory under the same name is never deleted); one line per
  course, the course's key; ctl_k_skipped (a fresh work directory, which
  finds no record) must be CAUGHT by what run 1 left. The environment's
  KILL_COURSES chooses them (restore_kill.chosen: all, the default, pr,
  none or keys);
- rec_c (design §9 (c), by the lead's ruling a verdict): node A beside
  the restore and the browse, from node A's state before the restore
  (capture m0), after the restore's cleanup (m1) and after the
  browse's (m2), and from the looks: rec_c_online (node A's pool and
  every device ONLINE with no errors at m1 and m2, its status
  returning), rec_c_events (no event of a vdev's classes of node A's
  pool queued from m0 to m2), rec_c_mounts (node A's mounts, snapshots'
  left out, at m1, m2 and every look are those of m0), rec_c_target
  (nothing but node A's own dataset mounted at one of node A's mount
  points, at m1, m2 and every look), rec_c_writer (the writer on node A
  still writes: its log device's write operations a second over 3 s
  above 0 and its count rising across them, at m1 and m2, and its count
  at m2 past m0's), rec_c_tool (the GUID tool's process tree, from its
  execve("/reguid") on in the agent's strace, opened none of node A's
  devices: the reguid rig's pins strace_names_original and tool_opens,
  here on the agent's own run; its premises: strace followed every
  thread, and the tool's tree holds its open of /dev/clone) and rec_c,
  the five and the tool's together. m0 not well (node A not ONLINE, the
  writer not writing) is the rig's error. Each of the five has a
  control the course makes in a short window of its own (ctl_c_*,
  C_EXPECTED, both directions); rec_c_tool's, ctl_c_tool, is an open of
  node A's device planted in the run's own trace, in a thread the tool
  spawned, which must make it FAILED (tool_control).
  info_c_opens says which programs of the agent's tree opened node A's
  devices (strace), recorded and not judged;
- the controls, run here after node A's pool is exported, each with a
  clone, a work directory, an altroot and a pool of its own and each
  cleaned up after: a restore with no rollback (ctl_rollback), no
  destroys (ctl_destroys), no renames back (ctl_renames), no properties
  (ctl_properties), one that mounts the root right after the import
  (ctl_early), one with the ruling's guards left out (ctl_unguarded: no
  canmount=off and no `zfs set -u`, as on #200's first runs, where
  setting m's mountpoint and inheriting m/i's mounted them), and a
  browse of the live datasets (ctl_head): the agent's test hooks
  --skip, --mount-early, --unguarded and --head. The restores are paused
  as the main one is. Each must make exactly the lines of the table
  EXPECTED fail, in either direction: a control that one line fewer or
  one line more catches is a FAILED line, so that each line is shown to
  work by a control and changing what the rig catches means changing
  the table on purpose. Every line is judged for every control,
  d_restore_early too (the review of #200, L1);
- info_mount: how the restore's mount step mounted the members: by
  setting canmount, or with `zfs mount` where that did not mount;
  info_mounted_early: the agent's own looks (`fact mounted_early`);
- info_zfs_set_u: whether this zfs sets a property without mounting
  (`zfs set -u`), from its usage text, for the ruling on
  d_restore_early;
- recorded and not judged: rec_a_restore and rec_a_browse (the steps'
  times; the clone is skyzfsd's, served from object storage, but the
  run is paused at each look and traced with strace, so the times are
  not the product's), rec_b (NA: no cache policy rig here),
  browse_overlay (NA: not judged by this rig).

Exit: 0 when every line holds, 1 when a line is FAILED (a restore or a
browse with a wrong result, node A disturbed, or a control that differs
from EXPECTED or C_EXPECTED), 2 for the rig's own error (an ERROR line).
"""
import hashlib
import json
import os
import re
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from cut_check import RigError  # noqa: E402
import restore_kill  # noqa: E402
from reguid_check import (EXEC, FD_BLOCK, OPEN, VDEV_CLASS, events, execs, fd_devices,  # noqa: E402
                          healthy, iostat_wops, named, not_whole, spawned, strace_files, unfollowed, window)

FORMAT = 'skyzfs-manifest'
RESTORE_STEPS = ('resolve', 'clone', 'rewrite', 'import', 'log', 'holds', 'members', 'aside', 'destroys',
                 'renames', 'properties', 'rollback', 'mount')
BROWSE_STEPS = ('resolve', 'clone', 'rewrite', 'import', 'mount')
# The agent's looks in a restore, in their order (crates/skyzfs-agent
# restore/run.rs): after the step of each name, skipped or not. Inside
# the members step, `set:K:DS` after each limit it sets to none (K of
# LIMITS, DS the member's name before the aside); inside the properties
# step, `set:K:DS` and `inherit:K:DS` after each; in the rollback step,
# `space:K:DS` after each limit it sets or returns with zfs inherit -S (a
# key of LIMITS, once the pool has freed what the rollbacks released).
RESTORE_POINTS = ('import', 'log', 'holds', 'members', 'aside', 'destroys', 'renames', 'properties', 'rollback')
NOT_INHERITED = ('quota', 'refquota', 'refreservation', 'reservation')
COUNT_LIMITS = ('filesystem_limit', 'snapshot_limit')
LIMITS = NOT_INHERITED + COUNT_LIMITS
# What `zfs get -s local` gives of a dataset whose ancestry has a count
# limit: ZFS's own counts, read-only, which ZFS adds to a dataset made or
# renamed there (node A gained them after T, run 47405615872). They are
# no property a restore sets, and d_restore_local leaves them out.
ZFS_COUNTS = ('filesystem_count', 'snapshot_count')
# The prefix of a member's name aside (crates/skyzfs-agent restore/plan.rs).
ASIDE = 'skz-restore-'
# Keys whose set: and inherit: points are paused at besides those the
# pool has locally: the plan's own and the course's.
POINT_KEYS = ('canmount', 'compression', 'mountpoint') + LIMITS
# A run of the agent, its pauses included.
DRIVE_LIMIT_S = 1200
MOUNTS = '/proc/self/mounts'

CONTROLS = (('ctl_rollback', 'restore', ['--skip', 'rollback']),
            ('ctl_destroys', 'restore', ['--skip', 'destroys']),
            ('ctl_renames', 'restore', ['--skip', 'renames']),
            ('ctl_properties', 'restore', ['--skip', 'properties']),
            ('ctl_early', 'restore', ['--mount-early']),
            ('ctl_unguarded', 'restore', ['--unguarded']),
            ('ctl_head', 'browse', ['--head']))
# The lines each control must make fail, and no others, on the course's
# pool (restore-record.sh): without the rollback the files and the newer
# snapshot are the cut's, and a's quota and m's reservation are left at
# the none the members step set (the rollback step sets them back), and
# the received limits of rcv and rcvn not in force; without the destroys
# a/c (gone aside with a and back) and new stay, with their snapshots;
# without the renames the members stay under their names aside, mounted
# there (a member not under its name is not held to its properties);
# without the properties the local ones and m's and m/i's places are the
# cut's, and rcv's received mount point is not in force; the root
# mounted after the import is mounted early, and canmount=off at
# the members step unmounts it; without the guards the properties step
# mounts m and m/i (run 47012872868, before the ruling); a browse of the heads
# mounts live datasets, whose GUIDs and files are the cut's.
EXPECTED = {
    'ctl_rollback': ('d_restore_content', 'd_restore_local', 'd_restore_received', 'd_restore_snapshots'),
    'ctl_destroys': ('d_restore_names', 'd_restore_snapshots'),
    'ctl_renames': ('d_restore_mounts', 'd_restore_names', 'd_restore_snapshots'),
    'ctl_properties': ('d_restore_local', 'd_restore_mounts', 'd_restore_received'),
    'ctl_early': ('d_restore_early',),
    'ctl_unguarded': ('d_restore_early',),
    'ctl_head': ('d_browse_content', 'd_browse_live', 'd_browse_mounts'),
}

# rec_c's controls, made by the course on node A in a window of their
# own (restore-record.sh, restore_c_controls), and the lines each must
# make fail: its log device offline through the second capture (the pool
# DEGRADED, a state change queued, and the writer's log writes gone);
# offline and online again before it (the events alone); a dataset of
# node A unmounted; a file system mounted over a mount point of node A's;
# the writer stopped.
C_SUBS = ('rec_c_online', 'rec_c_events', 'rec_c_mounts', 'rec_c_target', 'rec_c_writer')
C_EXPECTED = {
    'ctl_c_online': ('rec_c_events', 'rec_c_online', 'rec_c_writer'),
    'ctl_c_events': ('rec_c_events',),
    'ctl_c_mounts': ('rec_c_mounts',),
    'ctl_c_target': ('rec_c_target',),
    'ctl_c_writer': ('rec_c_writer',),
}


class Refused(Exception):
    """A manifest, a name or a place that does not read."""


def flat(text):
    return ' '.join(str(text).split())


def bounded(cmd, secs):
    """(status, stdout, stderr) of CMD under a limit that holds when the
    command cannot be killed (tests/lib/lim.sh's lim): at the limit it is
    killed and left behind, with status 124. subprocess's own timeout
    waits for the child it killed, and a command on a pool in trouble may
    never end (CLAUDE.md)."""
    with tempfile.TemporaryFile() as o, tempfile.TemporaryFile() as e:
        try:
            p = subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=o, stderr=e)
        except OSError as x:
            return 127, '', str(x)
        end = time.monotonic() + secs
        while p.poll() is None and time.monotonic() < end:
            time.sleep(0.05)
        rc = p.poll()
        if rc is None:
            try:
                p.kill()
            except OSError:
                pass
            rc = 124
        o.seek(0)
        e.seek(0)
        return rc, o.read().decode(errors='replace'), e.read().decode(errors='replace')


def run(cmd, timeout=600):
    return bounded(cmd, timeout)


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


# The manifest and the names, as the agent reads them (moved here from
# the restore rig's first stand-in agent when the real agent took its
# place).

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
        raise Refused(f'manifest version {m.get("version")}: the check reads 1')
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


def pool_mapped(name, old, new):
    """A name of pool `old` as a name in pool `new`."""
    if name == old:
        return new
    if not name.startswith(old + '/'):
        raise Refused(f'{name} is not of the pool {old}')
    return new + name[len(old):]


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


def strip_altroot(value, altroot):
    """A mountpoint as zfs get gives it under an altroot, as stored."""
    alt = altroot.rstrip('/')
    if alt and value.startswith(alt + '/'):
        return value[len(alt):]
    if alt and value == alt:
        return '/'
    return value


def parse_snaprow(out):
    """skyzfs-nodeb snap-row's output -> {'ref': [...], 'snaprow': [...], 'manifest': [...]}."""
    seen = {}
    for ln in out.splitlines():
        f = ln.split('\t')
        if f and f[0] in ('ref', 'snaprow', 'manifest'):
            seen[f[0]] = f[1:]
    return seen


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


def mount_rows(text):
    """The mount table's lines -> [(source, mount point, type, [options])]."""
    out = []
    for ln in (text or '').splitlines():
        p = ln.split()
        if len(p) >= 4:
            out.append((p[0].replace('\\040', ' '), p[1].replace('\\040', ' '), p[2], p[3].split(',')))
    return out


def of_pool(source, pool):
    return source == pool or source.startswith(pool + '/') or source.startswith(pool + '@')


def zfs_mounts(pool, text=None):
    """[(source, mount point, [options])] of a pool's datasets and
    snapshots in the mount table, deepest mount point first."""
    if text is None:
        with open(MOUNTS) as fh:
            text = fh.read()
    out = [(s, mp, o) for s, mp, kind, o in mount_rows(text) if kind == 'zfs' and of_pool(s, pool)]
    return sorted(out, key=lambda x: (-x[1].rstrip('/').count('/'), x[1]))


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
    f['canmount'] = dict(tsv(text_of('t-canmount.tsv'), 2))
    if not f['canmount']:
        raise RigError('t-canmount.tsv lists no filesystem')
    f['received'] = {}
    for n, k, v in tsv(text_of('t-received.tsv'), 3):
        f['received'].setdefault(n, {})[k] = v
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
    f['logs'] = log_devices(text_of('t-status.txt'))
    return f


def count_limits_line(text):
    """rcv-sources.tsv (zfs get -o property,source of the received member)
    -> the line info_count_limits: which count limits zfs send -p carried
    as received, so whether the agent's zfs inherit -S met one."""
    got = {p: src for p, src in tsv(text, 2)}
    if any(p not in got for p in COUNT_LIMITS):
        raise RigError('rcv-sources.tsv lacks a count limit')
    rcvd = [p for p in COUNT_LIMITS if got[p] == 'received']
    said = ', '.join(f'{p} {got[p]}' for p in COUNT_LIMITS)
    if rcvd:
        return ('info_count_limits', 'INFO', f'{said}: the restore returns {len(rcvd)} received count limit(s) '
                'with zfs inherit -S (judged by d_restore_local and d_restore_received)')
    return ('info_count_limits', 'INFO', f'{said}: zfs send -p carried no count limit as received, '
            'so zfs inherit -S on a count limit is not run here')


def rcv_cases_line(text):
    """rcv-cases.tsv (zfs get -o name,property,value,received,source of
    rcvx's and rcvoff's mountpoint and canmount, and rcvn's
    snapshot_limit) -> the line info_rcv_cases: what each case was at T.
    Judged by d_restore_local, d_restore_received and d_restore_mounts
    (rcvx's place is its parent's; rcvoff has none)."""
    rows = tsv(text, 5)
    if len(rows) != 5:
        raise RigError(f'rcv-cases.tsv holds {len(rows)} rows of five fields, want 5')
    return ('info_rcv_cases', 'INFO', '; '.join(f'{n.rsplit("/", 1)[-1]} {p}={v} (received {r}, {src})'
                                                 for n, p, v, r, src in rows))


def snaprow_group(text):
    """The group of snap-row's row (field 3 of its 7), or None."""
    row = parse_snaprow(text).get('snaprow', [])
    if len(row) == 7 and row[2].isdigit():
        return int(row[2])
    return None


def judge_cut(g, f):
    """[(line, verdict, detail)] for the cut snap/T names, and whether
    the restore is to be judged. Either line not holding is the rig's
    error: the input the restore's verdict needs is not there (a cut
    without T breaks design §5.2, which the cut and agent rigs judge)."""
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


def judge_control(key, r, err, judged, premise=None):
    """(verdict, detail) of a control against EXPECTED: every line is
    judged (the review of #200, L1). PREMISE: what is wrong with the
    run's pauses (pause_premise), the rig's error."""
    if r != 0:
        return 'ERROR', f'the control did not run: exit {r}: {flat(err)[-300:]}'
    if premise:
        return 'ERROR', f'the control\'s pauses do not hold: {"; ".join(premise)}'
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
    """The agent's `fact mounted_early N SRC=WHERE...` -> [SRC=WHERE]."""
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
        if n in f['local'] and local != settable(f['local'][n]):
            bad.append(f'{n}: local {sorted(local.items())} in the manifest, '
                       f'node A {sorted(settable(f["local"][n]).items())}')
    return bad


def place_at_t(f, name, pool):
    """Where `name` (node A's) mounted at T, as the restored pool `pool`
    mounts it: as at T, but under the pool's own name where the root's
    mountpoint was the default (a browse keeps node A's). None where the
    mountpoint is not a path or canmount at T (local or received) is not
    on."""
    v, src = f['mountpoints'].get(name, ('-', '-'))
    cm = f.get('canmount', {}).get(name) or f['local'].get(name, {}).get('canmount', 'on')
    if not v.startswith('/') or cm != 'on':
        return None
    root_v, root_src = f['mountpoints'].get(f['pool'], ('-', '-'))
    if pool and root_src == 'default' and src != 'local':
        old = '/' + f['pool']
        if v == old or v.startswith(old + '/'):
            v = '/' + pool + v[len(old):]
    return v


def mapped(name, f, pool):
    return pool_mapped(name, f['pool'], pool)


def settable(props):
    """PROPS without ZFS_COUNTS."""
    return {k: v for k, v in props.items() if k not in ZFS_COUNTS}


def local_as_restored(have, at_t):
    """A member's local properties as the restore leaves them, held
    against those at T: a canmount=on that T lacks (the mount step sets
    it) and a none (0) of a property that cannot be inherited that T
    lacks are T's. -> (local, [what was taken as T's])."""
    out, took = dict(have), []
    if out.get('canmount') == 'on' and 'canmount' not in at_t:
        del out['canmount']
        took.append('canmount=on')
    for k in NOT_INHERITED:
        if k in out and k not in at_t and out[k] in ('0', 'none'):
            took.append(f'{k}={out.pop(k)}')
    return out, took


def accepted_local(f, seen, pool):
    """[member: what local_as_restored took as T's], for an INFO line."""
    out = []
    for n in sorted(f['datasets']):
        x = mapped(n, f, pool)
        took = local_as_restored(settable(seen['local'].get(x, {})), settable(f['local'].get(n, {})))[1]
        if took:
            out.append(f'{x}: {" ".join(took)}')
    return out


def zfs_counts(f, seen, pool):
    """[member: ZFS's counts the restore left it, and T's], for an INFO
    line: what d_restore_local leaves out."""
    out = []
    for n in sorted(f['datasets']):
        x = mapped(n, f, pool)
        have = {k: v for k, v in seen['local'].get(x, {}).items() if k in ZFS_COUNTS}
        at_t = {k: v for k, v in f['local'].get(n, {}).items() if k in ZFS_COUNTS}
        if have or at_t:
            out.append(f'{x}: {" ".join(f"{k}={v}" for k, v in sorted(have.items())) or "none"} '
                       f'(at T {" ".join(f"{k}={v}" for k, v in sorted(at_t.items())) or "none"})')
    return out


def mount_fact(out):
    """The agent's `fact mounted N by_canmount A explicit B`."""
    for ln in out.splitlines():
        p = ln.split()
        if p[:2] == ['fact', 'mounted'] and len(p) == 7:
            return f'{p[2]} mounted: {p[4]} by setting canmount, {p[6]} with zfs mount'
    return 'no fact mounted: the restore did not reach its mount step'


# The agent's facts of received values and of the wait for frees (the
# lead's rulings on R1 and R2 of the review of #230), shown and not
# judged: the received values are judged by the lines d_restore_local,
# d_restore_received and d_restore_mounts.
R1_FACTS = ('limits_received', 'free_wait', 'limits_returned', 'places_received', 'places_differ',
            'canmount_received')


def agent_facts(out, keys):
    """The last `fact KEY ...` of OUT for each of KEYS, as `KEY VALUE...`,
    or `no KEY`; values cut at 120 characters."""
    last = {}
    for ln in out.splitlines():
        p = ln.split()
        if len(p) >= 2 and p[0] == 'fact' and p[1] in keys:
            last[p[1]] = ' '.join(p[1:])
    return '; '.join(last[k][:120] if k in last else f'no {k}' for k in keys)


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
    bl, br, bm, bc = [], [], [], []
    mounted = {src: mp for src, mp, _o in seen['mounts']}
    bm += [f'not a member mounted: {src} at {mp}' for src, mp, _o in seen['mounts'] if src not in want]
    compared, places = 0, 0
    for x, n in sorted(want.items()):
        if x not in have:
            continue
        at_t = settable(f['local'].get(n, {}))
        loc = local_as_restored(settable(seen['local'].get(x, {})), at_t)[0]
        if loc != at_t:
            bl.append(f'{x}: {sorted(loc.items())}, at T {sorted(at_t.items())}')
        # What was in force as received at T is so after the restore
        # (design §5.4, the ruling on R1): returned with zfs inherit -S,
        # and nothing in force as received that was not.
        rcvd, rcvd_t = seen['received'].get(x, {}), f['received'].get(n, {})
        if rcvd != rcvd_t:
            br.append(f'{x}: {sorted(rcvd.items())}, at T {sorted(rcvd_t.items())}')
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
    bad['d_restore_received'] = br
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



# The pauses and the looks.

def pause_points(old, new, names, keys):
    """The points a restore into the pool NEW is paused at: every generic
    look, set: and inherit: of each of KEYS, and space: of each of
    LIMITS, on each name of NAMES (node A's, of the pool OLD)
    mapped into NEW and on each name aside the members can have."""
    out = list(RESTORE_POINTS)
    mapped = sorted({pool_mapped(n, old, new) for n in names if n == old or n.startswith(old + '/')})
    mapped = sorted(set(mapped) | set(aside_names(new, mapped)))
    for k in sorted(set(keys)):
        for ds in mapped:
            out += [f'set:{k}:{ds}', f'inherit:{k}:{ds}']
    for k in LIMITS:
        for ds in mapped:
            out.append(f'space:{k}:{ds}')
    return out


def aside_names(root, mapped):
    """[the names the members of MAPPED (names of the pool ROOT) can have
    aside]: ROOT/ASIDE1 and on, as many as the members but the root, and
    one more for each name of MAPPED of that form, which the agent skips
    (restore/plan.rs, aside_plan). The properties and rollback steps act
    on these names when the renames are skipped (ctl_renames)."""
    if not mapped:
        return []
    taken = sum(n.startswith(f'{root}/{ASIDE}') for n in mapped)
    members = sum(n != root for n in mapped)
    return [f'{root}/{ASIDE}{k}' for k in range(1, members + taken + 1)]


def points_of(cdir, new):
    """pause_points from the course's files: the datasets and the local
    keys at T (t-datasets.tsv, t-local.tsv) and now (now-datasets.txt,
    now-local.tsv)."""
    def text(fn):
        with open(os.path.join(cdir, fn), errors='replace') as fh:
            return fh.read()
    t_names = [ln.split('\t')[0] for ln in text('t-datasets.tsv').splitlines() if ln]
    if not t_names:
        raise RigError('t-datasets.tsv lists no dataset')
    old = min(t_names, key=len)
    now_names = [ln.strip() for ln in text('now-datasets.txt').splitlines() if ln.strip()]
    keys = set(POINT_KEYS)
    for fn in ('t-local.tsv', 'now-local.tsv'):
        keys |= {k for _n, k, _v in tsv(text(fn), 3)}
    return pause_points(old, new, t_names + now_names, keys)


def table_look():
    """A look while the agent is paused: the whole mount table, read and
    not asked of any pool."""
    with open(MOUNTS, errors='replace') as fh:
        return {'t': time.monotonic_ns(), 'mounts': mount_rows(fh.read())}


# The driver's strace. The tool is PID 1 of a PID namespace of its own:
# its clones return the namespace's tids, and --pidns-translation adds
# the ones strace names its files by (#232's review, B1).
STRACE = ['strace', '-I1', '-f', '-ff', '-yy', '--pidns-translation']


_PLAIN_AGENT = {}


def plain_agent(agent):
    """['--plain'] where AGENT's help names it, else [] (M4.5f10-rigs, as
    tests/lib/skz-plain.sh's skz_plain_agent): f10 refuses the agent's
    restore and browse with no choice of encryption, and an agent from
    before M4.5f9 (the rig's agent_ref) refuses --plain as unknown. The
    answer is kept for each AGENT."""
    if agent not in _PLAIN_AGENT:
        try:
            p = subprocess.run([agent, 'help'], capture_output=True, text=True, timeout=30)
            said = p.stdout + p.stderr
        except (OSError, subprocess.SubprocessError):
            said = ''
        _PLAIN_AGENT[agent] = ['--plain'] if '--plain' in said else []
    return list(_PLAIN_AGENT[agent])


def drive(cdir, label, points, cmd, trace=False, limit=DRIVE_LIMIT_S, look=table_look):
    """Run CMD (the agent's restore or browse) paused at each of POINTS,
    looking at each pause; see the module's docs. -> its exit status, or
    'timeout'."""
    path = {x: os.path.join(cdir, f'{label}.{x}') for x in ('out', 'err', 'rc', 'pause', 'status')}
    for x in ('pause', 'status'):
        if os.path.exists(path[x]):
            os.unlink(path[x])
    if points:
        cmd = cmd + ['--pause-at', ','.join(points), '--pause-file', path['pause']]
    # The wrapper's file says when the agent has ended: with strace the
    # pipe stays open while strace traces the serve the agent leaves.
    argv = ['sh', '-c', '"$@"; echo $? > "$0"', path['status']] + cmd
    if trace:
        sdir = os.path.join(cdir, f'{label}-strace')
        os.makedirs(sdir, exist_ok=True)
        argv = STRACE + ['-o', os.path.join(sdir, 'run')] + argv
    end = time.monotonic() + limit
    rc, n, buf, eof = None, 0, b'', False
    with open(path['out'], 'wb') as out, open(path['err'], 'wb') as err, \
            open(os.path.join(cdir, f'{label}-looks.jsonl'), 'w') as looks:
        p = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=err,
                             start_new_session=True)
        fd = p.stdout.fileno()
        while not eof:
            if time.monotonic() > end:
                rc = 'timeout'
                break
            if select.select([fd], [], [], 0.2)[0]:
                chunk = os.read(fd, 65536)
                eof = not chunk
                out.write(chunk)
                out.flush()
                *lines, buf = (buf + chunk).split(b'\n')
                for ln in lines:
                    w = ln.decode(errors='replace').split(' ', 1)
                    if w[0] == 'paused' and len(w) == 2:
                        n += 1
                        looks.write(json.dumps(dict(look(), i=n, point=w[1])) + '\n')
                        looks.flush()
                        with open(path['pause'], 'w'):
                            pass
            elif _status(path['status']) is not None:
                break
        if rc == 'timeout':
            try:
                os.killpg(p.pid, signal.SIGKILL)
            except OSError:
                pass
            _ended(p, 10)
        else:
            st = _status(path['status'])
            if trace:
                p.send_signal(signal.SIGTERM)  # -I1: strace detaches and ends
            if not _ended(p, 30):
                try:
                    os.killpg(p.pid, signal.SIGKILL)
                except OSError:
                    pass
            rc = st if st is not None else p.poll()
        p.stdout.close()
        looks.write(json.dumps(dict(look(), i=n + 1, point='end')) + '\n')
    with open(path['rc'], 'w') as fh:
        fh.write(f'{rc}\n')
    return rc


def _status(path):
    try:
        with open(path) as fh:
            s = fh.read().strip()
    except OSError:
        return None
    return int(s) if s.isdigit() else None


def _ended(p, secs):
    end = time.monotonic() + secs
    while p.poll() is None and time.monotonic() < end:
        time.sleep(0.05)
    return p.poll() is not None


def read_looks(text):
    return [json.loads(ln) for ln in text.splitlines() if ln.strip()]


def early_from_looks(looks, pool):
    """[what of POOL was mounted at a look before the mount step]."""
    return [f'{s} at {mp} (at {lk["point"]})' for lk in looks if lk['point'] != 'end'
            for s, mp, _k, _o in lk['mounts'] if of_pool(s, pool)]


def fact_numbers(out, name, words):
    """The numbers of the last line `fact NAME ...` of OUT whose words
    after NAME are WORDS, with None for each number -> [int] or None."""
    got = None
    for ln in out.splitlines():
        p = ln.split()
        if p[:2] != ['fact', name] or len(p) != 2 + len(words):
            continue
        nums = [int(w) for w, want in zip(p[2:], words) if want is None and w.isdigit()]
        if all(w == want for w, want in zip(p[2:], words) if want is not None) and \
                len(nums) == words.count(None):
            got = nums
    return got


# The looks inside a step, by kind, and the fact that counts them: the
# members step's `set:K:DS` (each space limit set to none, `fact
# space_none N`), the properties step's `set:` and `inherit:` (`fact
# properties set N inherited M`), the rollback step's `space:` (`fact
# space_set N` plus `fact limits_returned N`, the received limits
# returned with zfs inherit -S since the agent's fix of R1, a808d58). A
# step skipped counts none; a step that ran (its `step` line) and did not
# say its fact makes premise_pause_points ERROR, as the agent says each at
# the step's end (#232's review): the count cannot be read. Each entry:
# step, kind, [(fact, its words, which number)], what was done.
PROPS = ['set', None, 'inherited', None]
STEP_LOOKS = (('members', 'set', [('space_none', [None], 0)], 'set to none'),
              ('properties', 'set', [('properties', PROPS, 0)], 'set'),
              ('properties', 'inherit', [('properties', PROPS, 1)], 'inherited'),
              ('rollback', 'space', [('space_set', [None], 0), ('limits_returned', [None], 0)],
               'set or returned'))


def pause_premise(out, looks):
    """[what is wrong with a restore's pauses]: every generic look paused
    once and in order; inside each step (the looks before its generic
    one) as many set:, inherit: and space: pauses as its fact says
    (STEP_LOOKS), and none in another step; each pause resumed, and a
    look of the rig's at each."""
    paused = [ln[len('paused '):] for ln in out.splitlines() if ln.startswith('paused ')]
    resumed = [ln[len('resumed '):] for ln in out.splitlines() if ln.startswith('resumed ')]
    bad = []
    generic = [p for p in paused if p in RESTORE_POINTS]
    if generic != list(RESTORE_POINTS):
        bad.append(f'paused at {" ".join(generic) or "no look"}, want {" ".join(RESTORE_POINTS)}')
    kinds = ('set:', 'inherit:', 'space:')
    other = [p for p in paused if p not in RESTORE_POINTS and not p.startswith(kinds)]
    if other:
        bad.append(f'paused at points not asked: {" ".join(other[:5])}')
    within, pending = {}, []
    for p in paused:
        if p in RESTORE_POINTS:
            for k in pending:
                within[(p, k)] = within.get((p, k), 0) + 1
            pending = []
        elif p.startswith(kinds):
            pending.append(p.split(':', 1)[0])
    if pending:
        bad.append(f'{len(pending)} {pending[0]}: points paused after the last look of a step')
    allowed = {(step, kind) for step, kind, *_ in STEP_LOOKS}
    ran = {name for name, *_x in steps(out, RESTORE_STEPS)[0]}
    unsaid = sorted({(step, fact) for step, _k, counts, _v in STEP_LOOKS for fact, words, _i in counts
                     if step in ran and fact_numbers(out, fact, words) is None})
    bad += [f'the {step} step ran and the agent did not say fact {fact}' for step, fact in unsaid]
    for (step, kind), n in sorted(within.items()):
        if (step, kind) not in allowed:
            bad.append(f'{n} {kind}: points paused in the {step} step, which has none')
    for step, kind, counts, verb in STEP_LOOKS:
        want = 0
        for fact, words, i in counts:
            nums = fact_numbers(out, fact, words)
            want += nums[i] if nums else 0
        n = within.get((step, kind), 0)
        if n != want:
            facts = ' + '.join(fact for fact, _w, _i in counts)
            bad.append(f'{n} {kind}: points paused in the {step} step, which says {want} {verb} '
                       f'(fact {facts}): a point it reached was not asked')
    if resumed != paused:
        bad.append(f'{len(paused)} paused, {len(resumed)} resumed')
    seen = [lk['point'] for lk in looks if lk['point'] != 'end']
    if seen != paused:
        bad.append(f'{len(seen)} looks of the rig for {len(paused)} pauses')
    return bad


# What a run left, for the check.

def seen_restore(pool, alt):
    if run(['zpool', 'list', '-H', pool], 60)[0]:
        return {'alt': alt, 'datasets': [], 'snapshots': [], 'holds': [], 'local': {}, 'received': {},
                'mounts': [], 'digest': {}, 'logs': []}
    s = {'alt': alt}
    s['datasets'] = must(['zfs', 'list', '-H', '-o', 'name', '-t', 'filesystem,volume', '-r', pool]).split()
    s['snapshots'] = must(['zfs', 'list', '-H', '-o', 'name', '-t', 'snapshot', '-r', pool]).split()
    s['holds'] = []
    if s['snapshots']:
        for ln in must(['zfs', 'holds', '-H'] + s['snapshots']).splitlines():
            p = ln.split('\t')
            if len(p) >= 2:
                s['holds'].append((p[0], p[1]))
    for key in ('local', 'received'):
        s[key] = {}
        out = must(['zfs', 'get', '-r', '-H', '-p', '-s', key, '-t', 'filesystem,volume',
                    '-o', 'name,property,value', 'all', pool])
        for n, k, v in tsv(out, 3):
            s[key].setdefault(n, {})[k] = strip_altroot(v, alt) if k == 'mountpoint' else v
    # Every mount of the pool, snapshots too: one that is not a member is
    # a line's to see.
    s['mounts'] = zfs_mounts(pool)
    s['digest'] = {src: digest_dir(mp) for src, mp, _o in s['mounts'] if '@' not in src}
    s['logs'] = log_devices(must(['zpool', 'status', '-g', pool]))
    return s


def seen_browse(pool, alt):
    if run(['zpool', 'list', '-H', pool], 60)[0]:
        return {'alt': alt, 'readonly': 'not imported', 'mounts': [], 'guids': {}, 'digest': {}}
    s = {'alt': alt, 'readonly': must(['zpool', 'get', '-H', '-o', 'value', 'readonly', pool]).strip()}
    s['mounts'] = zfs_mounts(pool)
    s['guids'] = {}
    for src, _mp, _o in s['mounts']:
        s['guids'][src] = int(must(['zfs', 'get', '-H', '-p', '-o', 'value', 'guid', src]).strip())
    s['digest'] = {mp: digest_dir(mp) for _s, mp, _o in s['mounts']}
    return s


KEPT = ('manifest', 'serve.out', 'serve.err')


def clean(pool, work, keep, label):
    """A run's cleanup, also of a run that failed, as the agent's advice
    has it: the pool's mounts (a browse mounts by hand), its export, the
    serve it left running (WORK/serve.pid), WORK; KEPT is copied to
    KEEP/LABEL-NAME first. -> [what failed]."""
    bad = []
    for x in KEPT:
        if os.path.isfile(os.path.join(work, x)):
            shutil.copyfile(os.path.join(work, x), os.path.join(keep, f'{label}-{x}'))
    with open(MOUNTS, errors='replace') as fh:
        rows = [r for r in mount_rows(fh.read()) if of_pool(r[0], pool)]
    for _s, mp, _k, _o in sorted(rows, key=lambda r: -r[1].rstrip('/').count('/')):
        rc, _o, err = bounded(['umount', mp], 60)
        if rc:
            bad.append(f'umount {mp}: exit {rc}: {flat(err)[-120:]}')
    if bounded(['zpool', 'list', '-H', pool], 30)[0] == 0:
        rc, _o, err = bounded(['zpool', 'export', pool], 120)
        if rc:
            rc, _o, err = bounded(['zpool', 'export', '-f', pool], 120)
        if rc:
            bad.append(f'zpool export {pool}: exit {rc}: {flat(err)[-200:]}')
    try:
        with open(os.path.join(work, 'serve.pid')) as fh:
            pid = int(fh.read().strip())
    except (OSError, ValueError):
        pid = None
    if pid:
        try:
            os.kill(pid, signal.SIGTERM)
            end = time.monotonic() + 30
            while time.monotonic() < end and os.path.exists(f'/proc/{pid}'):
                time.sleep(0.25)
            if os.path.exists(f'/proc/{pid}'):
                os.kill(pid, signal.SIGKILL)
        except OSError:
            pass
    shutil.rmtree(work, ignore_errors=True)
    return bad


def run_files(cdir, label):
    """What the course kept of its run LABEL: rc (int, or the text where
    it is not one), out, err, looks, seen (None where the look failed),
    manifest (bytes, or None)."""
    def text(fn):
        with open(os.path.join(cdir, fn), errors='replace') as fh:
            return fh.read()
    if not os.path.exists(os.path.join(cdir, f'{label}.rc')):
        raise RigError(f'no {label}.rc: the course did not run the {label}')
    r = {'rc': text(f'{label}.rc').strip(), 'out': text(f'{label}.out'), 'err': text(f'{label}.err')}
    if r['rc'].isdigit():
        r['rc'] = int(r['rc'])
    p = os.path.join(cdir, f'{label}-looks.jsonl')
    r['looks'] = read_looks(text(f'{label}-looks.jsonl')) if os.path.exists(p) else []
    p = os.path.join(cdir, f'seen-{label}.json')
    r['seen'] = json.loads(text(f'seen-{label}.json')) if os.path.exists(p) else None
    p = os.path.join(cdir, f'{label}-manifest')
    r['manifest'] = None
    if os.path.exists(p):
        with open(p, 'rb') as fh:
            r['manifest'] = fh.read()
    return r


def restore_lines(f, r, pool):
    """The lines of the course's restore into POOL (run_files)."""
    t, out, lines = f['t'], r['out'], []

    def holds(key, bad, good, verdict='FAILED'):
        lines.append((key, verdict, '; '.join(bad)) if bad else (key, 'ok', good))
    if r['manifest'] is None:
        holds('manifest_members', [f'no manifest: the restore did not resolve snap/{t}'], '', 'ERROR')
    else:
        try:
            manifest = parse_manifest(r['manifest'], t)
            holds('manifest_members', manifest_members(f, manifest),
                  f'{len(manifest["members"])} members, each @{t} node A\'s by GUID, local properties as at T',
                  'ERROR')
        except Refused as e:
            holds('manifest_members', [f'the manifest does not read: {e}'], '', 'ERROR')
    holds('d_restore_exit', [] if r['rc'] == 0 else [f'exit {r["rc"]}: {flat(r["err"])[-300:]}'], 'exit 0')
    got, bad = steps(out, RESTORE_STEPS)
    holds('d_restore_steps', bad, f'{len(got)} steps in order')
    holds('d_restore_logs_removed', logs_removed(out, f), f'node A\'s {len(f["logs"])} log device(s)')
    if r['rc'] == 0:
        n = sum(ln.startswith('paused ') for ln in out.splitlines())
        holds('premise_pause_points', pause_premise(out, r['looks']),
              f'{n} pauses, a look of the rig\'s at each, every point reached paused', 'ERROR')
    else:
        lines.append(('premise_pause_points', 'INFO', 'not judged: the restore did not end 0'))
    if r['seen'] is None:
        raise RigError('no seen-restore.json: the look at the restored pool failed (seen-restore.err)')
    seen = dict(r['seen'], early=early_from_looks(r['looks'], pool))
    judged, note = judge_restore(f, seen, pool, seen['alt'])
    for k, b in judged.items():
        if not b and pool not in seen['datasets']:
            # Nothing to find wrong in a pool that is not there: not an ok
            # (run 47355491306, a restore refused before its import).
            lines.append((k, 'NA', f'not judged: the pool {pool} was not imported'))
            continue
        holds(k, b, f'as at {t}' + (f': {note}' if k == 'd_restore_content' else ''))
    lines.append(('rec_a_restore', 'INFO', f'not judged (skyzfsd\'s clone, but paused at each look and traced): '
                  f'{times(got)}'))
    lines.append(('info_local_accepted', 'INFO', '; '.join(accepted_local(f, seen, pool)) or 'none'))
    lines.append(('info_zfs_counts', 'INFO', 'left out of d_restore_local: '
                  + ('; '.join(zfs_counts(f, seen, pool)) or 'none')))
    lines.append(('info_mount', 'INFO', mount_fact(out)))
    lines.append(('info_mounted_early', 'INFO', 'the agent\'s own looks: ' + (' '.join(mounted_early(out)) or 'none')))
    lines.append(('info_received', 'INFO', agent_facts(out, R1_FACTS)))
    return lines


def browse_lines(f, r, pool):
    """The lines of the course's browse of POOL (run_files)."""
    t, out, lines = f['t'], r['out'], []

    def holds(key, bad, good):
        lines.append((key, 'FAILED', '; '.join(bad)) if bad else (key, 'ok', good))
    holds('d_browse_exit', [] if r['rc'] == 0 else [f'exit {r["rc"]}: {flat(r["err"])[-300:]}'], 'exit 0')
    got, bad = steps(out, BROWSE_STEPS)
    holds('d_browse_steps', bad, f'{len(got)} steps in order')
    holds('d_browse_logs_removed', logs_removed(out, f), f'node A\'s {len(f["logs"])} log device(s)')
    if r['seen'] is None:
        raise RigError('no seen-browse.json: the look at the browsed pool failed (seen-browse.err)')
    for k, b in judge_browse(f, r['seen'], pool, r['seen']['alt']).items():
        if not b and r['seen']['readonly'] == 'not imported':
            lines.append((k, 'NA', f'not judged: the pool {pool} was not imported'))
            continue
        holds(k, b, f'as at {t}')
    lines.append(('rec_a_browse', 'INFO', f'not judged (skyzfsd\'s clone, traced): {times(got)}'))
    return lines


# The cases after the controls of rec_c, each in a publish of its own
# (restore-record.sh's restore_escape, restore_dotdot, restore_nologin
# and restore_heads). snap/T2 (esc): esc holds b, an absolute link to a
# directory of the host, and esc/b lies beneath it; the control ein
# holds c, a relative link to its own directory real, and ein/c lies
# beneath it; the runs must refuse esc/b at its turn in the mount order.
# snap/T3 (dd): dd holds l, an absolute link to the host's sub, and
# dd/c's mount point is DD/l/../m; snap/T4 (nl): nl holds l, a link to
# the host's sub, and nl/c's mount point is NL/l/nologin/../../x; the
# runs must refuse the dotted place before any mount (#230 at 0ce4c60,
# B-2). snap/T5 (hd): no dotted place; hf/c's place is a file in hf and
# hl/c's a dangling link in hl, for the browse of the heads.

REFUSED = re.compile(r'(\S+): its mount point (\S+) is (\S+) with its links followed, '
                     r'not under the altroot (\S+); it was not mounted, nor anything after it in the order')
# M3.5b (the lead's Q2): a failure in any step, the mount step included,
# is undone, so the members mounted before the refused one are unmounted
# again and the pool exported. The restore's error names them (c2c5d83's
# words; `none` when there were none); the undo's `undo unmount SOURCE
# PLACE` lines say where each was mounted.
MOUNTED_BEFORE = re.compile(r'; mounted before it: (.*?); the members after it in the order were not mounted '
                            r'\(canmount=off\)')
UNDONE = 'skyzfs-agent: what the {kind} made is undone: '


def undo_unmounts(out):
    """{source: place} of the run's `undo unmount` lines."""
    got = {}
    for ln in out.splitlines():
        w = ln.split()
        if len(w) == 4 and w[:2] == ['undo', 'unmount']:
            got[w[2]] = w[3]
    return got


# CASE -> what its refusing runs must show: the member refused, its mount
# point under node A's, where it leads under the host's directory (esc),
# the members mounted before it with where they lie under node A's mount
# point (esc), and what the host's directory holds.
CASES = {
    'esc': {'member': 'esc/b', 'place': '/esc/b', 'real': '',
            'mounted': (('esc', '/esc'), ('ein/c', '/ein/real')), 'entries': []},
    'dd': {'member': 'dd/c', 'place': '/dd/l/../m', 'entries': ['sub']},
    'nl': {'member': 'nl/c', 'place': '/nl/l/nologin/../../x', 'entries': ['sub']},
    'hd': {'entries': ['sub']},
}
# A restore's refusal names them after its own words (M3.5b, 1518bc74:
# not as lying outside the altroot, which a dotted place need not).
DOTS_RESTORE = 'mount points refused before the log is added (design §5.4): '
DOTS = ('the place "{place}" has a ".." component, and zfs mount makes each prefix of it a directory before it '
        'resolves the dots (design §5.4)')


def read_host(text):
    """host-LABEL.tsv -> (the altroot with its links followed, [entries
    of the host's directory], [mount lines on it or beneath it])."""
    rows = [ln.split('\t', 1) for ln in text.splitlines() if ln]
    alt = [v for k, v in rows if k == 'alt']
    if len(alt) != 1 or any(k not in ('alt', 'entry', 'mount') for k, _v in rows):
        raise RigError(f'host look not alt, entry and mount rows with one alt: {text[:200]!r}')
    return alt[0], [v for k, v in rows if k == 'entry'], [v for k, v in rows if k == 'mount']


def mount_of(kind, mounts, pool, n):
    """The source of member N in the run's MOUNTS ({source: place}): the
    dataset in a restore, its one snapshot in a browse of snapshots."""
    if kind != 'browse':
        return f'{pool}/{n}' if f'{pool}/{n}' in mounts else None
    at = [s for s in mounts if s.startswith(f'{pool}/{n}@')]
    return at[0] if len(at) == 1 else None


def host_untouched(e, host, mounts, entries):
    """What was made in or mounted on the host's directory beyond the
    case's own ENTRIES."""
    _alt, got, on_host = host
    h = e['host'].rstrip('/')
    bad = [f'on the host\'s directory: {s} at {mp}' for s, mp in sorted(mounts.items())
           if mp == h or mp.startswith(h + '/')]
    bad += [f'mounted on the host\'s directory: {m}' for m in on_host]
    if sorted(got) != sorted(entries):
        bad.append(f'the host\'s directory holds {sorted(got)}, want {sorted(entries)}')
    return bad


def refusal_judge(case, kind, e, r, host, pool):
    """What the refusing run of KIND (restore, browse) of CASE into POOL
    did wrong: [] when it ended 1 with the agent's words on the member
    (the clone's name in a restore, node A's in a browse; the mount point
    under the altroot as given, as ZFS has it; where it leads and the
    altroot with their links followed); the members before it had been
    mounted where they lie with their links followed and the member not,
    as the undo's unmount lines say; the run was undone (its words, the
    pool exported, nothing of it mounted or imported after); and nothing
    more in or on the host's directory. A restore also names what was
    mounted before it, which is what the undo unmounted. E is CASE.tsv's,
    R run_files', HOST read_host's."""
    c, alt_real = CASES[case], host[0]
    bad = []
    if r['rc'] != 1:
        bad.append(f'exit {r["rc"]}, want 1: {flat(r["err"])[-300:]}')
    who = f'{pool}/{c["member"]}' if kind == 'restore' else f'{e["nodea"]}/{c["member"]}'
    want = (who, r['seen']['alt'].rstrip('/') + e['mnt'] + c['place'], e['host'] + c['real'], alt_real)
    got = REFUSED.findall(r['err'])
    if got != [want]:
        bad.append(f'the agent\'s words {got}, want {[want]}')
    unmounted = undo_unmounts(r['out'])
    for n, place in c['mounted']:
        s, mp = mount_of(kind, unmounted, pool, n), alt_real + e['mnt'] + place
        if s is None or unmounted[s] != mp:
            bad.append(f'{n}: {s and unmounted[s] or "not unmounted by the undo"}, want mounted at {mp} and '
                       'unmounted by the undo')
    m = c['member']
    bad += [f'{m} was mounted: {s} at {mp}' for s, mp in sorted(unmounted.items())
            if s == f'{pool}/{m}' or s.startswith(f'{pool}/{m}@')]
    if not any(ln.startswith(UNDONE.format(kind=kind)) for ln in r['err'].splitlines()):
        bad.append(f'no "{UNDONE.format(kind=kind)}" line: {flat(r["err"])[-200:]}')
    if f'undo export {pool}' not in r['out'].splitlines():
        bad.append(f'no "undo export {pool}" line')
    mounts = {s: mp for s, mp, _o in r['seen']['mounts']}
    bad += [f'mounted after the undo: {s} at {mp}' for s, mp in sorted(mounts.items())]
    if r['seen'].get('datasets') if kind == 'restore' else r['seen'].get('readonly') != 'not imported':
        bad.append(f'{pool} is imported after the undo')
    if kind == 'restore':
        before = MOUNTED_BEFORE.findall(r['err'])
        up = sorted(s for s in unmounted if '@' not in s)
        if len(before) != 1 or sorted(before[0].split()) != (up or ['none']):
            bad.append(f'mounted before it as said {before}, as unmounted {up}')
    return bad + host_untouched(e, host, {**unmounted, **mounts}, c['entries'])


def said(err, words):
    """The agent's lines on stderr that end with WORDS."""
    return [ln for ln in err.splitlines() if ln.startswith('skyzfs-agent: ') and ln.endswith(' ' + words)]


def dots_judge(case, kind, e, r, host, pool):
    """What the run of KIND (restore, browse) of CASE into POOL did wrong:
    [] when it ended 5 with the agent's words on the member's dotted place
    (by node A's name; a restore's after DOTS_RESTORE, naming no other
    member), nothing of the pool mounted (a
    restore's mount step not run), and nothing in or on the host's
    directory."""
    c = CASES[case]
    bad = [] if r['rc'] == 5 else [f'exit {r["rc"]}, want 5: {flat(r["err"])[-300:]}']
    words = f'{e["nodea"]}/{c["member"]}: ' + DOTS.format(place=e['mnt'] + c['place'])
    if kind == 'restore':
        words = DOTS_RESTORE + words
    if len(said(r['err'], words)) != 1:
        bad.append(f'the agent\'s words {flat(r["err"])[-300:]!r}, want one line ending {words!r}')
    if kind == 'restore':
        got, _b = steps(r['out'], RESTORE_STEPS)
        if any(n == 'mount' for n, *_x in got):
            bad.append('the mount step ran')
    mounts = {s: mp for s, mp, _o in r['seen']['mounts']}
    bad += [f'mounted: {s} at {mp}' for s, mp in sorted(mounts.items())]
    return bad + host_untouched(e, host, mounts, c['entries'])


def unplaced(out):
    """The members a browse of the heads skipped (fact browse_unplaced
    NAME WHY)."""
    return sorted(p[2] for p in (ln.split(None, 3) for ln in out.splitlines())
                  if len(p) == 4 and p[0] == 'fact' and p[1] == 'browse_unplaced')


# Why the browse of the heads skips hf/c and hl/c: the resolver's own
# refusal (`cannot resolve PATH: ...`, the agent's real_path), with the
# kind of place, so that the line shows which guard acted and not only
# that the member was skipped; mount_read_only's `no place at` would
# skip them too (#232's third look). The fact's words, as the agent
# writes them (run 47493926371), with spaces as `_`.
HEAD_WHY = {'hf/c': re.compile(r'^(error:_)?cannot_resolve_.*not_a_directory', re.I),
            'hl/c': re.compile(r'^(error:_)?cannot_resolve_.*a_dangling_symbolic_link', re.I)}


def unplaced_why(out):
    """{member: why} of fact browse_unplaced NAME WHY."""
    return {p[2]: (p[3] if len(p) == 4 else '') for p in (ln.split(None, 3) for ln in out.splitlines())
            if len(p) >= 3 and p[0] == 'fact' and p[1] == 'browse_unplaced'}


def head_judge(e, r, host, pool):
    """What the browse of the heads of snap/T5 did wrong: [] when it ended
    0, skipped hf/c (a file at its place) and hl/c (a dangling link) and
    no other, each for the resolver's reason (HEAD_WHY), mounted dd/c at
    its place DD/m, and left the host's directory as made."""
    alt_real = host[0]
    bad = [] if r['rc'] == 0 else [f'exit {r["rc"]}, want 0: {flat(r["err"])[-300:]}']
    want = sorted(f'{e["nodea"]}/{n}' for n in ('hf/c', 'hl/c'))
    if unplaced(r['out']) != want:
        bad.append(f'unplaced {unplaced(r["out"])}, want {want}')
    why = unplaced_why(r['out'])
    for m, words in HEAD_WHY.items():
        got = why.get(f'{e["nodea"]}/{m}')
        if got is not None and not words.search(got.strip()):
            bad.append(f'{m} unplaced for "{got.strip()[:200]}", want the resolver\'s ({words.pattern})')
    mounts = {s: mp for s, mp, _o in r['seen']['mounts']}
    mp = alt_real + e['mnt'] + '/dd/m'
    if mounts.get(f'{pool}/dd/c') != mp:
        bad.append(f'dd/c: {mounts.get(f"{pool}/dd/c", "not mounted")}, want mounted at {mp}')
    return bad + host_untouched(e, host, mounts, CASES['hd']['entries'])


# CASE -> its lines: (line, kind, label, pool).
CASE_RUNS = {
    'esc': (('d_escape_restore', 'restore', 'restore-esc', 'skze'),
            ('d_escape_browse', 'browse', 'browse-esc', 'skzf')),
    'dd': (('d_dotdot_restore', 'dots-restore', 'restore-dd', 'skzg'),
           ('d_dotdot_browse', 'dots-browse', 'browse-dd', 'skzj')),
    'nl': (('d_nologin_restore', 'dots-restore', 'restore-nl', 'skzi'),),
    'hd': (('d_head_unplaced', 'head', 'head-hd', 'skzh'),),
}


def case_lines(case, cdir, text_of, verdicts):
    """The lines of CASE's runs; NA where its publish was a verdict."""
    keys = [k for k, *_x in CASE_RUNS[case]]
    if not os.path.exists(os.path.join(cdir, f'{case}.tsv')):
        if any(p == f'publish_{case}' for p, _t in verdicts):
            return [(k, 'NA', f'not run: the case {case} was not published (course_publish_{case})') for k in keys]
        raise RigError(f'no {case}.tsv: the course did not run the case {case}')
    e = dict(tsv(text_of(f'{case}.tsv'), 2))
    if sorted(e) != ['host', 'mnt', 'nodea', 't']:
        raise RigError(f'{case}.tsv not t, mnt, host and nodea: {sorted(e)}')
    lines = []
    for key, kind, label, pool in CASE_RUNS[case]:
        r = run_files(cdir, label)
        if r['seen'] is None:
            raise RigError(f'no seen-{label}.json: the look at the {label}\'s pool failed')
        host = read_host(text_of(f'host-{label}.tsv'))
        if kind == 'head':
            bad, good = head_judge(e, r, host, pool), 'exit 0; hf/c and hl/c unplaced; dd/c at its place'
        elif kind.startswith('dots-'):
            c = CASES[case]
            bad = dots_judge(case, kind[5:], e, r, host, pool)
            good = (f'exit 5 on {c["member"]}\'s place {e["mnt"]}{c["place"]}, before any mount; '
                    f'the host\'s directory as made')
        else:
            c = CASES[case]
            bad = refusal_judge(case, kind, e, r, host, pool)
            good = (f'exit 1 at {pool}\'s {c["member"]}, its place leading to {e["host"]}{c["real"]}; '
                    f'{" and ".join(n for n, _p in c["mounted"])} mounted before it and the run undone; '
                    'the host\'s directory as made')
        lines.append((key, 'FAILED', '; '.join(bad)) if bad else (key, 'ok', f'snap/{e["t"]}: {good}'))
    return lines


# The bar on the altroot's parent (design §5.4): a restore whose altroot's
# parent is 0750, and a browse whose altroot's parent is private but
# whose parent above is 0777 and not sticky, must each be refused (exit
# 5) before anything: no step, no pool imported, nothing mounted, no
# clone served.
BARS = (('d_bar_restore', 'restore', 'bar-restore', 'skzd0'),
        ('d_bar_browse', 'browse', 'bar-browse', 'skzd1'))
# The agent's words for each bar (skyzfs-agent's private_refusals), on
# the directory Node.bar_alt made with the bad mode: the whole of its
# reason, so that a refusal for anything else, or for more, is FAILED
# (#232's review, B3).
PRIVATE_WORDS = "the altroot's private directory does not keep other users out (design §5.4): "
BAR_WHY = {'bar-restore': '{top} has mode 0750: no group or other bit may be set',
           'bar-browse': '{top} has mode 0777, and is not sticky: another user can write in it'}


def bar_words(label, alt):
    """The words the agent must end its refusal of the altroot ALT, which
    Node.bar_alt made for LABEL, with."""
    top = os.path.dirname(alt) if label == 'bar-restore' else os.path.dirname(os.path.dirname(alt))
    return PRIVATE_WORDS + BAR_WHY[label].format(top=top)


# An altroot given through a link (#230 at 0ce4c60, B-1): the restore's
# altroot lies beneath a link to a private directory, the browse's is a
# link to one; each must end 5 with the agent's words on the link before
# anything, and nothing may be made where the link leads.
LINKS = (('d_altroot_link_restore', 'restore', 'link-restore', 'skzd2'),
         ('d_altroot_link_browse', 'browse', 'link-browse', 'skzd3'))
LINK_WORDS = ("the altroot {alt} holds a symbolic link: {link} holds {to}. ZFS is given the altroot "
              "as typed, so its path must hold no link (design §5.4): give {give}")


def link_judge(kind, r, cdir, label, link, to):
    # The restore's altroot lies beneath the link and the browse's is the
    # link; the agent names the path to give instead: the altroot with the
    # link followed.
    alt, give = ((os.path.join(link, 'alt'), os.path.join(to, 'alt')) if kind == 'restore' else (link, to))
    bad = bar_judge(kind, r, cdir, label, LINK_WORDS.format(alt=alt, link=link, to=to, give=give))
    made = sorted(os.listdir(to))
    if made:
        bad.append(f'made where the link leads ({to}): {made}')
    return bad


def bar_judge(kind, r, cdir, label, words):
    """What the run R of KIND, which the agent must refuse with WORDS
    before anything, did wrong: [] when it ended 5 with one line of the
    agent's ending with WORDS, ran no step, imported and mounted nothing
    and served no clone."""
    bad = [] if r['rc'] == 5 else [f'exit {r["rc"]}, want 5: {flat(r["err"])[-300:]}']
    if len(said(r['err'], words)) != 1:
        bad.append(f'the agent\'s words {flat(r["err"])[-300:]!r}, want one line ending {words!r}')
    got, _b = steps(r['out'], RESTORE_STEPS if kind == 'restore' else BROWSE_STEPS)
    if got:
        bad.append(f'steps run: {" ".join(s for s, *_x in got)}')
    s = r['seen']
    if (s.get('datasets') if kind == 'restore' else s.get('readonly') != 'not imported'):
        bad.append('the pool was imported')
    bad += [f'mounted: {src} at {mp}' for src, mp, _o in s['mounts']]
    bad += [f'the clone was served ({label}-{f})' for f in ('serve.out', 'serve.err')
            if os.path.exists(os.path.join(cdir, f'{label}-{f}'))]
    return bad


# rec_c: node A beside the restore and the browse.

def read_node_a(text):
    """nodea.tsv (ROLE PATH MAJ,MIN) -> {'pool', 'guid', 'paths', 'devs', 'log'}."""
    a = {'paths': [], 'devs': []}
    for role, path, dev in tsv(text, 3):
        if role in ('pool', 'guid'):
            a[role] = path
        else:
            a['paths'].append(path)
            if dev != '-':
                a['devs'].append(dev)
            if role == 'log':
                a['log'] = path
    if not all(k in a for k in ('pool', 'guid', 'log')) or not a['guid'].isdigit():
        raise RigError('nodea.tsv lacks the pool, its GUID or its log device')
    a['guid'] = int(a['guid'])
    return a


def capture(cdir, label):
    """The course's capture LABEL of node A (restore-record.sh's cstate)."""
    def text(fn):
        p = os.path.join(cdir, fn)
        if not os.path.exists(p):
            raise RigError(f'no {fn}: the course did not take the capture {label}')
        with open(p, errors='replace') as fh:
            return fh.read()
    c = {'label': label, 'status': text(f'c-status-{label}.txt'), 'status_rc': text(f'c-status-{label}.txt.rc').strip(),
         'mounts': mount_rows(text(f'c-mounts-{label}.txt')), 'iostat': text(f'c-iostat-{label}.txt'),
         'events': text(f'c-events-{label}.txt'), 'events_rc': text(f'c-events-{label}.txt.rc').strip()}
    w = text(f'c-writer-{label}.txt').split()
    c['writer'] = [int(x) for x in w] if len(w) == 2 and all(x.isdigit() for x in w) else None
    return c


def node_a_mounts(rows, pool):
    """{(source, mount point)} of node A's datasets in a mount table, its
    snapshots' left out (an automount comes and goes on its own)."""
    return {(s, mp) for s, mp, _k, _o in rows if of_pool(s, pool) and '@' not in s}


def c_online(c):
    if c['status_rc'] != '0':
        return [f'{c["label"]}: zpool status ended {c["status_rc"]} (124: it did not return)']
    why = healthy(c['status'])
    return [f'{c["label"]}: {why}'] if why else []


def c_events(before, after, known, a):
    """(the vdev events of node A queued between the captures, [why the
    window is not known whole])."""
    why = []
    for c in (before, after):
        if c['events_rc'] != '0':
            why.append(f'{c["label"]}: zpool events ended {c["events_rc"]}')
        w = not_whole(c['events'])
        if w:
            why.append(f'{c["label"]}: {w}')
    new, w = window(before['events'], after['events'], known)
    why += [f'{before["label"]} to {after["label"]}: {x}' for x in w]
    bad = [f'{before["label"]} to {after["label"]}: {e["class"]} eid {e.get("eid")}' for e in new
           if VDEV_CLASS.match(e['class']) and (e.get('pool_guid') == a['guid'] or e.get('pool') == a['pool'])]
    return bad, why


def c_mounts(base, rows, a, where):
    got = node_a_mounts(rows, a['pool'])
    return ([f'{where}: {s} no longer at {mp}' for s, mp in sorted(base - got)]
            + [f'{where}: {s} at {mp}, not at m0' for s, mp in sorted(got - base)])


def c_target(targets, rows, a, where):
    return [f'{where}: {s} ({k}) at node A\'s {mp}' for s, mp, k, _o in rows
            if mp in targets and not (of_pool(s, a['pool']) and '@' not in s)]


def c_writer(c, a):
    w = iostat_wops(c['iostat'], a['log'])
    bad = []
    if w is None or w <= 0:
        bad.append(f'{c["label"]}: {w if w is not None else "no"} write operations a second on {a["log"]}')
    if c['writer'] is None or c['writer'][1] <= c['writer'][0]:
        bad.append(f'{c["label"]}: the writer\'s count {c["writer"]} not rising over the 3 s')
    return bad


def eids(c):
    return [e.get('eid') for e in events(c['events'])]


def judge_c(before, after, a):
    """({sub: [what is wrong]}, [why not known]) of a control's window:
    node A from capture BEFORE to capture AFTER."""
    base = node_a_mounts(before['mounts'], a['pool'])
    targets = {mp for _s, mp in base}
    ev, why = c_events(before, after, (), a)
    return {'rec_c_online': c_online(after), 'rec_c_events': ev,
            'rec_c_mounts': c_mounts(base, after['mounts'], a, after['label']),
            'rec_c_target': c_target(targets, after['mounts'], a, after['label']),
            'rec_c_writer': c_writer(after, a)}, why


def judge_c_control(key, judged, why):
    if why:
        return 'ERROR', f'the window is not known whole: {"; ".join(why)[:300]}'
    caught = tuple(sorted(k for k, b in judged.items() if b))
    want = tuple(sorted(C_EXPECTED[key]))
    if caught == want:
        return 'CAUGHT', f'by {" ".join(caught)}'
    if not caught:
        return 'FAILED', 'not caught: no line differs'
    return 'FAILED', f'caught by {" ".join(caught)}, C_EXPECTED {" ".join(want)}: ' + \
        '; '.join(b[0] for k, b in sorted(judged.items()) if b)[:300]


def rec_c_lines(caps, looks, a):
    """The main window's lines: caps the captures m0, m1, m2; looks
    [(run, [look])], the restore's and the browse's."""
    m0, m1, m2 = caps
    lines = []
    pre = c_online(m0) + c_writer(m0, a)
    if pre:
        lines.append(('premise_c_node_a', 'ERROR', 'node A not well before the restore: ' + '; '.join(pre)))
    else:
        lines.append(('premise_c_node_a', 'ok', 'node A ONLINE and written before the restore'))
    sub = {}
    sub['rec_c_online'] = (c_online(m1) + c_online(m2), [])
    b1, w1 = c_events(m0, m1, (), a)
    b2, w2 = c_events(m1, m2, eids(m0), a)
    sub['rec_c_events'] = (b1 + b2, w1 + w2)
    base = node_a_mounts(m0['mounts'], a['pool'])
    targets = {mp for _s, mp in base}
    mb = c_mounts(base, m1['mounts'], a, 'm1') + c_mounts(base, m2['mounts'], a, 'm2')
    tb = c_target(targets, m1['mounts'], a, 'm1') + c_target(targets, m2['mounts'], a, 'm2')
    n = 0
    for run_, lks in looks:
        for lk in lks:
            n += 1
            where = f'{run_} at {lk["point"]}'
            mb += c_mounts(base, lk['mounts'], a, where)
            tb += c_target(targets, lk['mounts'], a, where)
    sub['rec_c_mounts'] = (mb, [])
    sub['rec_c_target'] = (tb, [])
    wb = c_writer(m1, a) + c_writer(m2, a)
    if m0['writer'] and m2['writer'] and m2['writer'][1] <= m0['writer'][1]:
        wb.append(f'the writer\'s count {m2["writer"][1]} at m2, {m0["writer"][1]} at m0')
    sub['rec_c_writer'] = (wb, [])
    good = {'rec_c_online': 'node A ONLINE, no errors, at m1 and m2',
            'rec_c_events': 'no vdev event of node A from m0 to m2',
            'rec_c_mounts': f'node A\'s {len(base)} mounts as at m0, at m1, m2 and {n} looks',
            'rec_c_target': f'nothing else at node A\'s {len(targets)} mount points, at m1, m2 and {n} looks',
            'rec_c_writer': 'the log written and the count rising at m1 and m2'}
    for k in C_SUBS:
        bad, why = sub[k]
        if pre:
            lines.append((k, 'ERROR', 'not judged: node A was not well before the restore (premise_c_node_a)'))
        elif bad:
            lines.append((k, 'FAILED', '; '.join(bad)[:600]))
        elif why:
            lines.append((k, 'ERROR', 'the window is not known whole: ' + '; '.join(why)[:300]))
        else:
            lines.append((k, 'ok', good[k]))
    return lines


def tool_tree(texts):
    """(tid, {tid: text}) of the GUID tool's process tree in an strace -ff
    of the agent's tree: the thread whose execve("/reguid") succeeded, from
    that call on, and every thread or process spawned from there on, by
    the tid strace names its file by (reguid_check.spawned: inside the
    tool's PID namespace a clone returns the namespace's tid, and strace
    --pidns-translation gives the file's after it; #232's review, B1).
    (None, {}) unless exactly one such exec is in the trace."""
    tids = execs(texts)
    if len(tids) != 1:
        return None, {}
    root = tids[0]
    lines = texts[root].splitlines()
    i = next(i for i, ln in enumerate(lines) if EXEC.match(ln))
    out = {root: '\n'.join(lines[i + 1:])}
    todo = [root]
    while todo:
        for tid in sorted(spawned(out[todo.pop()])):
            if tid in texts and tid not in out:
                out[tid] = texts[tid]
                todo.append(tid)
    return root, out


# The tool's clone as the launcher's namespace names it (the reguid rig's
# pin of the tool's four opens).
TOOL_CLONE = '/dev/clone'


def clone_openers(tree):
    """The tids of TREE with an open of TOOL_CLONE that succeeded."""
    out = []
    for tid, text in sorted(tree.items()):
        for ln in text.splitlines():
            m = OPEN.match(ln)
            if m and m.group(1) == TOOL_CLONE and int(m.group(2)) >= 0:
                out.append(tid)
                break
    return out


def tool_line(texts, a, label):
    """(verdict, detail) of rec_c_tool for one run's strace. Its premises,
    each ERROR where it does not hold (#232's review, B1): one execve of
    /reguid; every tid a clone, clone3, fork or vfork returned has a file
    of its own, and only the first file (the agent, which strace started)
    has none that made it, as the reguid rig's premise_strace_follows;
    the tool's tree holds the tool's own open of its clone (TOOL_CLONE),
    so the tree is the one that did the tool's I/O. An open of node A's
    devices that the trace does show is FAILED whatever a premise says, the
    premise that did not hold named beside it (#232's second look): a
    premise that fails says that the trace may hide one, not that the
    one it shows does not count."""
    root, tree = tool_tree(texts)
    if root is None:
        return 'ERROR', f'{label}: {len(execs(texts))} execve("/reguid") in the trace of {len(texts)} threads, ' \
                        'want one: the tool not seen'
    why = []
    n, missing, unmade = unfollowed(texts)
    if missing or len(unmade) != 1:
        why.append(f'strace did not follow the agent\'s tree: {n} tids spawned, {len(missing)} '
                   f'with no file of their own ({" ".join(map(str, missing[:5]))}), {len(unmade)} files that no '
                   f'clone or fork made ({" ".join(map(str, unmade[:5]))}), want 0 and 1')
    if not clone_openers(tree):
        why.append(f'the tool\'s {len(tree)} threads hold no open of {TOOL_CLONE}: not the tree '
                   'that did the tool\'s I/O')
    hits = named(tree, a['paths'])
    devs = sorted(set(fd_devices(tree)) & set(a['devs']))
    if hits or devs:
        also = f' (and {"; ".join(why)})' if why else ''
        return 'FAILED', f'{label}: the tool\'s tree named node A\'s devices: ' + \
            '; '.join(hits[:3] + [f'an fd on {d}' for d in devs]) + also
    if why:
        return 'ERROR', f'{label}: ' + '; '.join(why)
    return 'ok', f'{label}: the tool\'s {len(tree)} threads opened none of node A\'s devices'


def tool_control(texts, a, label):
    """(verdict, detail) of ctl_c_tool for one run: the run's own trace,
    with an open of node A's first device planted in the last thread of
    the tool's tree, other than its first, that opened TOOL_CLONE (a
    thread of libzpool's, as the tool's I/O runs); CAUGHT where tool_line
    then says FAILED. A kernel control cannot make the launched tool open
    node A's devices, which its namespace does not hold; this one shows
    that the judge reads the threads the tool spawned, on a real trace
    (#232's review, B1). ERROR where the run's own line is not ok or the
    tool spawned no thread that opened its clone."""
    got = tool_line(texts, a, label)
    if got[0] != 'ok':
        return 'ERROR', f'{label}: not made: the run\'s own rec_c_tool is {got[0]}'
    root, tree = tool_tree(texts)
    at = [t for t in clone_openers(tree) if t != root]
    if not at or not a['paths'] or not a['devs']:
        return 'ERROR', f'{label}: not made: no thread the tool spawned opened {TOOL_CLONE}, or node A has ' \
                        'no device'
    path, dev = a['paths'][0], a['devs'][0].replace(',', ':')
    planted = dict(texts)
    planted[at[-1]] = texts[at[-1]] + f'\nopenat(AT_FDCWD, "{path}", O_RDONLY) = 9<{path}<block {dev}>>'
    v, d = tool_line(planted, a, label)
    if v == 'FAILED':
        return 'CAUGHT', f'{label}: an open of {path} planted in thread {at[-1]} of {len(tree)}'
    return 'FAILED', f'{label}: an open of {path} planted in thread {at[-1]} of {len(tree)} not caught: {v}: {d}'


def line_worst(verdicts):
    """The verdict of a line judged once per run: FAILED where any run
    failed, even where another could not be judged, as a failure is a
    verdict and ERROR is not (#232's third look); else ERROR where any
    run could not be judged, or none was; else ok."""
    if any(v == 'FAILED' for v in verdicts):
        return 'FAILED'
    if not verdicts or any(v != 'ok' for v in verdicts):
        return 'ERROR'
    return 'ok'


def control_worst(verdicts):
    """The verdict of a control made once per run: FAILED (missed) where
    any run missed it, even where another could not be made, as a miss is
    a verdict and ERROR is not (#232's second look); else ERROR where any
    run could not make it; else CAUGHT."""
    if any(v == 'FAILED' for v in verdicts):
        return 'FAILED'
    if not verdicts or any(v != 'CAUGHT' for v in verdicts):
        return 'ERROR'
    return 'CAUGHT'


EXECVE = re.compile(r'^execve\("([^"]*)", .*\)\s*=\s*0$')


def opens_by_program(texts, a):
    """{program: count} of the successful opens in an strace -ff of a
    process tree that name one of node A's paths or give an fd on one of
    its devices. A thread's program is its last execve's so far, else its
    spawner's."""
    parent = {}
    for tid, text in texts.items():
        for child in spawned(text):
            parent.setdefault(child, tid)
    first = {}
    for tid, text in texts.items():
        for ln in text.splitlines():
            m = EXECVE.match(ln)
            if m:
                first[tid] = os.path.basename(m.group(1))
                break

    def inherited(tid):
        seen = set()
        while tid in parent and tid not in seen:
            seen.add(tid)
            tid = parent[tid]
            if tid in first:
                return first[tid]
        return '?'
    out = {}
    for tid, text in texts.items():
        prog = None
        for ln in text.splitlines():
            m = EXECVE.match(ln)
            if m:
                prog = os.path.basename(m.group(1))
                continue
            m = OPEN.match(ln)
            if not m or int(m.group(2)) < 0:
                continue
            fds = {f'{x},{y}' for x, y in FD_BLOCK.findall(ln)}
            if m.group(1) in a['paths'] or fds & set(a['devs']):
                k = prog or inherited(tid)
                out[k] = out.get(k, 0) + 1
    return out


class Node:
    """The controls' runs of the agent, each with a clone, a work
    directory, an altroot and a pool of its own, on node A's machine once
    node A's pool is exported."""

    def __init__(self, cdir, name):
        e = {k: os.environ.get(k, '') for k in ('CUT_AGENT', 'CUT_LAUNCHER', 'CUT_REGUID', 'CUT_CLONE_SKYZFSD',
                                                'SKZ_S3_ENDPOINT', 'SKZ_S3_BUCKET')}
        missing = [k for k, v in e.items() if not v]
        if missing:
            raise RigError(f'{" ".join(missing)} must be set')
        self.e, self.cdir, self.name = e, cdir, name
        for key, fn in (('work', 'work.txt'), ('alts', 'alts.txt')):
            with open(os.path.join(cdir, fn)) as fh:
                setattr(self, key, fh.read().strip())
            if not getattr(self, key).startswith('/'):
                raise RigError(f'{fn} names no absolute directory')

    def bar_alt(self, label):
        """An altroot the agent must refuse (BARS), beside the course's
        private directory: under a parent of 0750 for the restore; under
        a private parent whose own parent is 0777 and not sticky for the
        browse."""
        top = os.path.join(os.path.dirname(self.alts), f'skz-{label}')
        shutil.rmtree(top, ignore_errors=True)
        os.mkdir(top)
        if label == 'bar-restore':
            os.chmod(top, 0o750)
            return os.path.join(top, 'alt')
        os.chmod(top, 0o777)
        os.mkdir(os.path.join(top, 'd'))
        os.chmod(os.path.join(top, 'd'), 0o700)
        return os.path.join(top, 'd', 'alt')

    def link_alt(self, label):
        """(altroot, link, where it leads) for LINKS: an empty private
        directory in the course's own, and a link to it beside that; the
        restore's altroot lies beneath the link, the browse's is the
        link. The altroot is not made."""
        to = os.path.join(self.alts, f'to-{label}')
        os.mkdir(to, 0o700)
        link = os.path.join(os.path.dirname(self.alts), f'skz-{label}')
        if os.path.lexists(link):
            os.unlink(link)
        os.symlink(to, link)
        return (os.path.join(link, 'alt') if label == 'link-restore' else link), link, to

    def args(self, cmd, label, pool, t, alt, work):
        """The agent's command line for a run LABEL (its clone's name is
        the label's), without --log; plain where the agent offers the
        choice (plain_agent)."""
        return [self.e['CUT_AGENT'], cmd, '--endpoint', self.e['SKZ_S3_ENDPOINT'], '--bucket',
                self.e['SKZ_S3_BUCKET'], '--source', f'cut-{self.name}', '--snapshot', t,
                '--clone', f'{self.name}-{label.replace("_", "-")}', '--pool', pool, '--altroot', alt,
                '--work', work, '--launcher', self.e['CUT_LAUNCHER'], '--reguid', self.e['CUT_REGUID'],
                '--skyzfsd', self.e['CUT_CLONE_SKYZFSD'], '--run-dir', os.path.join(self.work, 'crun')
                ] + plain_agent(self.e['CUT_AGENT'])

    def log(self, label):
        """A new log device's file for a restore LABEL, 256 MiB."""
        log = os.path.join(self.work, f'ralog-{label}.img')
        fd = os.open(log, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        try:
            os.posix_fallocate(fd, 0, 256 << 20)
        finally:
            os.close(fd)
        return log

    def go(self, cmd, label, pool, t, extra, points, alt=None, make=True):
        alt = alt or os.path.join(self.alts, label)
        work = os.path.join(self.work, f'ra-{label}')
        if make:
            os.makedirs(alt, exist_ok=True)
        args = self.args(cmd, label, pool, t, alt, work)
        log = None
        if cmd == 'restore':
            log = self.log(label)
            args += ['--log', log]
        try:
            drive(self.cdir, label, points, args + extra)
            seen = seen_restore(pool, alt) if cmd == 'restore' else seen_browse(pool, alt)
        finally:
            bad = clean(pool, work, self.cdir, label)
            if log:
                os.unlink(log)
        if bad:
            raise RigError(f'cleaning up {label} failed: {"; ".join(bad)}')
        r = run_files(self.cdir, label)
        r['seen'] = seen
        return r


def main(argv=None):
    argv = sys.argv if argv is None else argv
    if len(argv) == 4 and argv[1] == 'digest':
        ds, top = argv[2], argv[3]
        for p, h in sorted(digest_dir(top).items()):
            print(f'{ds}\t{p}\t{h}')
        return 0
    if len(argv) == 4 and argv[1] == 'points':
        print('\n'.join(points_of(argv[2], argv[3])))
        return 0
    if len(argv) >= 8 and argv[1] == 'drive' and argv[5] in ('trace', 'plain') and argv[6] == '--':
        with open(argv[4]) as fh:
            points = [ln.strip() for ln in fh if ln.strip()]
        rc = drive(argv[2], argv[3], points, argv[7:], trace=argv[5] == 'trace')
        return 0 if isinstance(rc, int) else 3
    if len(argv) == 6 and argv[1] == 'seen' and argv[2] in ('restore', 'browse'):
        s = (seen_restore if argv[2] == 'restore' else seen_browse)(argv[3], argv[4])
        with open(argv[5], 'w') as fh:
            json.dump(s, fh)
        return 0
    if len(argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = argv[1], os.path.abspath(argv[2])
    cdir = os.path.join(rdir, 'r')
    t0 = time.monotonic()
    rep = Report(name)
    put = rep.put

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
        put(*count_limits_line(text_of('rcv-sources.tsv')))
        put(*rcv_cases_line(text_of('rcv-cases.tsv')))
        a = read_node_a(text_of('nodea.tsv'))
        r = run_files(cdir, 'restore')
        for line in restore_lines(f, r, 'skzr'):
            put(*line)
        b = run_files(cdir, 'browse')
        for line in browse_lines(f, b, 'skzb'):
            put(*line)
        verdicts = read_verdicts(os.path.join(cdir, 'verdicts.tsv'))
        for case in CASE_RUNS:
            for line in case_lines(case, cdir, text_of, verdicts):
                put(*line)
        caps = [capture(cdir, x) for x in ('m0', 'm1', 'm2')]
        lines_c = rec_c_lines(caps, [('restore', r['looks']), ('browse', b['looks'])], a)
        tool = [tool_line(strace_files(os.path.join(cdir, f'{x}-strace'), 'run'), a, x) for x in ('restore', 'browse')]
        lines_c.append(('rec_c_tool', line_worst([v for v, _d in tool]), '; '.join(d for _v, d in tool)))
        ctl = [tool_control(strace_files(os.path.join(cdir, f'{x}-strace'), 'run'), a, x)
               for x in ('restore', 'browse')]
        ctl_c_tool = ('ctl_c_tool', control_worst([v for v, _d in ctl]), '; '.join(d for _v, d in ctl))
        for line in lines_c:
            put(*line)
        verdicts = [v for k, v, _d in lines_c if k.startswith('rec_c_') or k == 'premise_c_node_a']
        put('rec_c', 'FAILED' if 'FAILED' in verdicts else 'ERROR' if 'ERROR' in verdicts else 'ok',
            f'{len(verdicts)} lines: ' + ' '.join(f'{k[6:]} {v}' for k, v, _d in lines_c if k.startswith('rec_c_')))
        for key in C_EXPECTED:
            judged, why = judge_c(capture(cdir, f'{key}-b'), capture(cdir, f'{key}-a'), a)
            put(key, *judge_c_control(key, judged, why))
        put(*ctl_c_tool)
        opens = {}
        for x in ('restore', 'browse'):
            for k, v in opens_by_program(strace_files(os.path.join(cdir, f'{x}-strace'), 'run'), a).items():
                opens[f'{x}:{k}'] = v
        put('info_c_opens', 'INFO', 'opens of node A\'s devices by the agent\'s tree: '
            + (', '.join(f'{k} {v}' for k, v in sorted(opens.items())) or 'none'))
        put('browse_overlay', 'NA', 'not judged by this rig')
        put('rec_b', 'NA', 'no cache policy here: the cache rig\'s (M3.1)')
        usage = run(['zfs', 'set'], 60)[2]
        put('info_zfs_set_u', 'INFO', f'zfs set takes -u: {"yes" if zfs_set_u(usage) else "no"} ({flat(usage)[:160]})')

        node = Node(cdir, name)
        for i, (key, cmd, extra) in enumerate(CONTROLS):
            pool = f'skzc{i}'
            pts = points_of(cdir, pool) if cmd == 'restore' else []
            c = node.go(cmd, key, pool, t, extra, pts)
            if cmd == 'restore':
                premise = pause_premise(c['out'], c['looks']) if c['rc'] == 0 else None
                seen = dict(c['seen'], early=early_from_looks(c['looks'], pool))
                judged = judge_restore(f, seen, pool, seen['alt'])[0]
            else:
                premise, judged = None, judge_browse(f, c['seen'], pool, c['seen']['alt'])
            put(key, *judge_control(key, c['rc'], c['err'], judged, premise))
        for key, cmd, label, pool in BARS:
            alt = node.bar_alt(label)
            c = node.go(cmd, label, pool, t, [], [], alt=alt)
            bad = bar_judge(cmd, c, cdir, label, bar_words(label, alt))
            put(key, *(('FAILED', '; '.join(bad)) if bad else
                       ('ok', f'exit 5 with the bar\'s words ({BAR_WHY[label].format(top="D")[2:]}) '
                              'before any step, import or mount')))
        for key, cmd, label, pool in LINKS:
            alt, link, to = node.link_alt(label)
            c = node.go(cmd, label, pool, t, [], [], alt=alt, make=False)
            bad = link_judge(cmd, c, cdir, label, link, to)
            put(key, *(('FAILED', '; '.join(bad)) if bad else
                       ('ok', f'exit 5 on the link {link} before any step, import or mount; nothing made in {to}')))
        kill_set, unknown = restore_kill.chosen(os.environ.get('KILL_COURSES', 'all'))
        if unknown:
            raise RigError(f'KILL_COURSES names no course {" ".join(unknown)}')
        me = sys.modules[__name__]
        for n, course in enumerate(kill_set):
            try:
                put(*restore_kill.run_course(me, node, f, t, course, n))
            except RigError as e:
                if str(e).startswith('cleaning up'):
                    raise
                put(course[0], 'ERROR', str(e))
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
