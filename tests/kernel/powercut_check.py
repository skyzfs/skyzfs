#!/usr/bin/env python3
"""A power cut inside an interval, under a daemon that uploads (M2's exit, gap (1)).

powercut-rig.sh records the daemon's own disk, as the replay rig's jobs
"through skyzfsd" do (replay_daemon.py): the volume's directory is on
xfs over dm-log-writes, and the pool's only device is the ublk device
that `skyzfsd serve` makes of it. Here the daemon uploads (its volume
was made with `create --endpoint --bucket --volume`, so it holds its
cuts and keeps the intent map). The recording:

  1. the pool, then files, each fsynced, and `zpool sync`s, until the
     uploader has committed a delta cut C_k (after the seed, which is
     whole);
  2. the freeze: object storage stopped and its data directory copied
     (the bucket at C_k), then the mark `pc-freeze`;
  3. the interval: files, each fsynced (`fsync-N`), and `zpool sync`s
     (`sync-K-C`): cuts are taken and held, and none is committed;
  4. the mark `pc-end`; then the pool is exported and the daemon killed
     (after the end mark: no prefix checked sees them).

A prefix of the lower disk's write log inside the interval is the disk
after a power cut there; the bucket is then as it was at the freeze,
since nothing is committed while the store is down. For each prefix
checked, this script makes the node as the next boot finds it and
carries on as an operator would:

  - the lower disk at the prefix under a throwaway dm-snapshot, its file
    system mounted (its journal replayed), the bucket put back to the
    copy made at the freeze (replay_daemon.Daemon makes the disk);
  - `skyzfsd serve` started as after a reboot (an empty run directory,
    a boot id it has not seen: --boot-id-file, a test hook), with its
    uploads and the recording's holder; the status's `intent_state`
    says whether the start took the intent map up (`taken_up`) or
    began one anew (`begun`);
  - the pool imported writable; every file whose fsync (or a sync after
    it) came before the prefix must be there, as it was written;
  - a new file, then snapshot T published by the stand-in agent
    (publish_agent.py, `flow --sync`: the publish is not under test
    here), which ends once `snap/T` names a cut the uploader committed;
  - the pool exported, and node B (nodeb_check.NodeB) imports `snap/T`
    from the bucket alone: T's files, each as the source held it, and
    every copy of every block;
  - the daemon stopped (SIGTERM, exit 0).

So each prefix shows that the first commit after a power cut inside an
interval, onto the head C_k that the bucket kept, is a whole pool: a
delta onto C_k where the start took the intent map up (and the release
of C_k was durable), a whole cut where it did not. Which it was is
recorded for each prefix (`rule`), and judged by node B alone.

Which prefixes (BUDGET): the first flush boundary after the freeze,
each `zpool sync` mark in the interval, the end of the interval, and an
even sample of the other flush boundaries in it, up to BUDGET prefixes
in all (8 by default); `full` checks every flush boundary in the
interval, with no limit. The summary says how many were checked of how
many there are.

The negative control, ctl_map: at the last checked prefix whose start
took the map up and whose commit was a delta, the same prefix again,
with every bit of the map's bit pages cleared before the start and each
page's checksum (CRC-32C, the crate's `seal`) put back, so that the
start takes up a map that names no region: the regions written in the
interval are then missing from the delta, and node B must fail. The
control is built only when that start took the map up naming no region
(`intent_named_at_start` 0); otherwise it is the rig's error. The map's
layout is the crate's (crates/skyzfs-local/src/inplace/intent.rs):
pages of 4096 bytes, a header page, then bit pages that start with
their page number (u64, little-endian), whose bits run from byte 8 to
4092, and that end with the CRC-32C of bytes 0..4092 (u32,
little-endian).

Lines (results.tsv: KEY, VERDICT, BASIS, TEXT; the summary's table):
  premise_delta       (rig) a delta cut was committed before the freeze
  premise_held        (rig) the interval took cuts and committed none
  premise_interval    (rig) the interval holds at least one flush boundary
  obs_prefixes        how many prefixes were checked: how many of the
                      interval's flush boundaries, and how many marks (each
                      sync, the end: records of their own); the budget
  pin_every_prefix    (server) every checked prefix: started, imported,
                      its files there, T published, node B whole, stopped
  obs_rules           the starts that took the map up or began one, and
                      the commits by rule (delta, whole)
  ctl_map             (control) CAUGHT, where node B failed on the map
                      that names nothing
Exit: 0 every line holds; 1 a verdict against the daemon (a prefix
failed, the control was missed); 2 the rig's own error (a premise, a
command of the rig, a control not built).

Usage: powercut_check.py --work W --out OUT --log LOG --base BASE
    --skyzfsd SKYZFSD --volume vol --volume-name NAME --holder H
    --s3-data DIR --s3-frozen DIR --s3-down CMD --s3-up CMD
    --pool-mnt MNT [--budget N|full] [--serve-arg ARG]...
The environment gives node B's tool and bucket (SKZ_NODEB,
SKZ_S3_ENDPOINT, SKZ_S3_BUCKET) and the store's keys.
"""
import argparse
import hashlib
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import traceback
import uuid

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import logwrites  # noqa: E402
import nodeb_check  # noqa: E402
import replay_daemon as rd  # noqa: E402
from cut_check import POOL  # noqa: E402
from replay_check import files_at, flush_points, fsync_marks, fsynced_at, parse_marks, run, spread  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
FREEZE = 'pc-freeze'
END = 'pc-end'
BUDGET = 8
CTL_HOOK = 'rig:ctl-map'
PUBLISH_S = 600
STOP_S = 60
# The kernel's boot id, as the daemon's commands read it
# (skyzfs-control's BOOT_ID).
BOOT_ID = '/proc/sys/kernel/random/boot_id'
IMPORT_S = 300
JUDGED = ('start', 'import', 'files', 'publish', 'export', 'node B', 'stop')

# The intent map (crates/skyzfs-local/src/inplace/intent.rs).
MAP_NAME = 'intent.map'
MAP_MAGIC = b'SKZINTNT'
MAP_VERSION = 2
PAGE = 4096
BITS_AT = 8
SUM_AT = PAGE - 4


class RigError(Exception):
    """The rig's own error: exit 2, no verdict."""


def _crc32c_table():
    table = []
    for i in range(256):
        c = i
        for _ in range(8):
            c = (c >> 1) ^ 0x82F63B78 if c & 1 else c >> 1
        table.append(c)
    return table


CRC_TABLE = _crc32c_table()


def crc32c(data):
    """CRC-32C (Castagnoli), as the crate's `crc32c::crc32c`."""
    c = 0xFFFFFFFF
    for b in data:
        c = CRC_TABLE[(c ^ b) & 0xFF] ^ (c >> 8)
    return c ^ 0xFFFFFFFF


def page_whole(page):
    return crc32c(page[:SUM_AT]) == int.from_bytes(page[SUM_AT:PAGE], 'little')


def clear_map(data):
    """The map with every bit of its bit pages cleared and each page sealed again
    -> (new bytes, bits that were set, bit pages). ValueError where the map
    is not one this control knows (another format, a torn page)."""
    if len(data) < 2 * PAGE or len(data) % PAGE:
        raise ValueError(f'{len(data)} bytes is not a header and whole bit pages')
    if data[:8] != MAP_MAGIC:
        raise ValueError('no intent map magic')
    version = int.from_bytes(data[8:12], 'little')
    if version != MAP_VERSION:
        raise ValueError(f'version {version}, not {MAP_VERSION}')
    out = bytearray(data)
    bits = 0
    pages = len(data) // PAGE - 1
    for p in range(0, pages + 1):
        page = bytes(out[p * PAGE:(p + 1) * PAGE])
        if not page_whole(page):
            raise ValueError(f'page {p} is torn: its checksum does not hold')
        if p == 0:
            continue
        if int.from_bytes(page[:8], 'little') != p:
            raise ValueError(f'bit page {p} names page {int.from_bytes(page[:8], "little")}')
        bits += sum(bin(b).count('1') for b in page[BITS_AT:SUM_AT])
        new = bytearray(page)
        new[BITS_AT:SUM_AT] = bytes(SUM_AT - BITS_AT)
        new[SUM_AT:] = crc32c(bytes(new[:SUM_AT])).to_bytes(4, 'little')
        out[p * PAGE:(p + 1) * PAGE] = new
    return bytes(out), bits, pages


def find_map(vol):
    """The intent map's path in the volume's directory, or None."""
    p = os.path.join(vol, MAP_NAME)
    if os.path.isfile(p):
        return p
    for root, _, names in os.walk(vol):
        if MAP_NAME in names:
            return os.path.join(root, MAP_NAME)
    return None


def mark_at(records, text):
    """The prefix just after the mark `text`, or None."""
    for i, r in enumerate(records):
        if r.get('mark') == text:
            return i + 1
    return None


def interval_plan(records, budget):
    """-> (the prefixes to check as [(n, kind)], the flush boundaries in the interval).

    The interval is from the freeze mark to the end mark, both in it.
    Required: the first flush boundary after the freeze, each sync mark,
    and the end; the other flush boundaries fill the budget, evenly
    spread (`full`: all of them)."""
    f, e = mark_at(records, FREEZE), mark_at(records, END)
    if f is None or e is None or e < f:
        raise RigError(f'the log has no {FREEZE} mark followed by a {END} mark')
    flushes = [n for n in flush_points(records) if f < n <= e]
    kind = {}
    if flushes:
        kind[flushes[0]] = 'first flush'
    for n, _, _ in parse_marks(records):
        if f < n <= e:
            kind.setdefault(n, 'sync')
    kind.setdefault(e, 'end')
    rest = [n for n in flushes if n not in kind]
    if budget == 'full':
        pick = rest
    else:
        pick = spread(rest, max(int(budget) - len(kind), 0))
    for n in pick:
        kind[n] = 'flush'
    return sorted(kind.items()), flushes


def due_files(records, n):
    """How many files (f.0, f.1, ...) must be there after a power cut at prefix n."""
    return max(files_at(parse_marks(records), n), fsynced_at(fsync_marks(records), n))


def in_boot(boot, argv):
    """argv as a daemon command started with `--boot-id-file BOOT` sees it.

    `skyzfsd status` and `detach` compare the volume's attachment record
    with the kernel's boot id and know nothing of the serve's test hook:
    against a daemon that runs under another boot id they find nothing
    attached, and status gives no counters. So the command runs in a
    mount namespace of its own, with BOOT bound over the kernel's boot
    id; the rest of the machine does not see it."""
    return (['unshare', '-m', '--propagation', 'private', 'sh', '-c',
             f'mount --bind "$1" {BOOT_ID} && shift && exec "$@"', 'sh', boot] + list(argv))


def counters_read(st):
    """Whether a status read has the counters a judged line rests on."""
    return all(k in st for k in ('intent_state', 'upload_rule', 'uploaded', 'uploaded_whole'))


def status_said(st):
    return ' '.join(f'{k} {v}' for k, v in st.items())[-200:] or 'nothing'


def read_status(text):
    out = {}
    for ln in text.splitlines():
        k, _, v = ln.partition(' ')
        if k and k not in out:
            out[k] = v
    return out


def read_manifest(text):
    """The recording's manifest: `f.N<TAB>sha256` lines, in order -> [(name, digest)]."""
    out = []
    for ln in text.splitlines():
        if not ln:
            continue
        name, _, dig = ln.partition('\t')
        if name != f'f.{len(out)}' or len(dig) != 64:
            raise RigError(f'a manifest line that is not f.{len(out)} and its digest: {ln!r}')
        out.append((name, dig))
    return out


def sha256_of(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for b in iter(lambda: f.read(1 << 20), b''):
            h.update(b)
    return h.hexdigest()


def files_verdict(have, want):
    """have: {name: digest or None (missing)} for the due files -> (ok, detail)."""
    missing = [n for n, _ in want if have.get(n) is None]
    differ = [n for n, d in want if have.get(n) is not None and have[n] != d]
    if missing or differ:
        return False, f'{len(want)} due: {len(missing)} missing {missing[:3]}, {len(differ)} differ {differ[:3]}'
    return True, f'{len(want)} files, each as written'


def choose_control(results):
    """The prefix for ctl_map: the last checked prefix that passed, whose
    start took the map up and whose commits after it were deltas only."""
    for r in reversed(results):
        if r.get('ok') and r.get('intent_state') == 'taken_up' and r.get('rule') == 'delta' \
                and r.get('uploaded_whole') == '0':
            return r['n']
    return None


def control_verdict(r):
    """ctl_map's result -> (verdict, as it must be?, detail). Built only where
    the start took up a map that names nothing."""
    if r.get('ctl_bits') is None:
        return 'NOT BUILT', None, r.get('detail', 'the map was not cleared')
    if r.get('intent_state') != 'taken_up' or r.get('named_at_start') != '0':
        return 'NOT BUILT', None, (f"the start did not take the cleared map up naming nothing: intent_state "
                                   f"{r.get('intent_state')}, intent_named_at_start {r.get('named_at_start')}")
    if r.get('failed') == 'node B':
        return 'CAUGHT', True, f"{r['ctl_bits']} bits cleared; node B: {r.get('detail', '')}"
    if r.get('ok'):
        return 'MISSED', False, f"{r['ctl_bits']} bits cleared, and node B found snap/{r.get('T')} whole"
    # A stage before node B failed: the control shows nothing either way.
    return 'NOT BUILT', None, f"failed at {r.get('failed')} before node B: {r.get('detail', '')}"


class PowerCut(rd.Daemon):
    """The node after a power cut at a prefix: replay_daemon.Daemon makes the disk, serve() the rest."""

    def __init__(self, a, idx, records, manifest):
        super().__init__(a, idx)
        self.records = records
        self.manifest = manifest
        self.alt = os.path.join(a.work, 'alt')
        os.makedirs(self.alt, exist_ok=True)

    def s3_reset(self):
        """The bucket as it was at the freeze."""
        a = self.a
        rc_, out, _ = run(['bash', '-c', a.s3_down], 120)
        if rc_:
            raise RigError(f'the store did not stop: {out.strip()[-200:]}')
        # The directory itself is the store's bind mount: emptied and
        # filled, never replaced.
        rc_, out, _ = run(['find', a.s3_data, '-mindepth', '1', '-delete'], 300)
        if rc_:
            raise RigError(f'emptying the store failed: {out.strip()[-200:]}')
        rc_, out, _ = run(['cp', '-a', os.path.join(a.s3_frozen, '.'), a.s3_data], 600)
        if rc_:
            raise RigError(f'putting the bucket back failed: {out.strip()[-200:]}')
        rc_, out, _ = run(['bash', '-c', a.s3_up], 120)
        if rc_:
            raise RigError(f'the store did not start: {out.strip()[-200:]}')

    def status(self, vol, run_dir, boot):
        rc_, out, _ = run(in_boot(boot, [self.a.skyzfsd, 'status', '--dir', vol, '--run-dir', run_dir]), 30)
        return read_status(out) if rc_ == 0 else {'said': out.strip()[-200:]}

    def serve(self, image, hooks, info):
        n = info['n'] = self.at
        pc = info
        vol = os.path.join(self.mnt, self.a.volume)
        self.s3_reset()
        if CTL_HOOK in hooks:
            path = find_map(vol)
            if path is None:
                return 'rig: ctl_map', f'no {MAP_NAME} in the volume at prefix {n}'
            with open(path, 'rb') as f:
                data = f.read()
            try:
                new, bits, pages = clear_map(data)
            except ValueError as e:
                return 'rig: ctl_map', f'{MAP_NAME} at prefix {n}: {e}'
            with open(path, 'r+b') as f:
                f.write(new)
                f.flush()
                os.fsync(f.fileno())
            pc['ctl_bits'], pc['ctl_pages'] = bits, pages
        run_dir = tempfile.mkdtemp(prefix='skz-pc-run.', dir=rd.RUN_PARENT)
        boot = run_dir + '.boot'
        with open(boot, 'w') as f:
            f.write(str(uuid.uuid4()) + '\n')
        pdir = os.path.join(self.a.out, 'prefixes', str(n) + ('-ctl' if CTL_HOOK in hooks else ''))
        os.makedirs(pdir, exist_ok=True)
        out_path, err_path = os.path.join(pdir, 'serve.out'), os.path.join(pdir, 'serve.err')
        cmd = ([self.a.skyzfsd, 'serve', '--dir', vol, '--run-dir', run_dir, '--boot-id-file', boot,
                '--holder', self.a.holder] + self.serve_args)
        with open(out_path, 'w') as o, open(err_path, 'w') as e:
            p = subprocess.Popen(cmd, stdout=o, stderr=e)
        state = {'imported': False, 'boot': boot}
        try:
            return self._steps(p, vol, run_dir, pdir, out_path, err_path, hooks, pc, state)
        finally:
            if state['imported']:
                rc_, out, _ = run(['zpool', 'export', '-f', POOL], 120)
                if rc_:
                    pc['abort'] = f'the pool stayed imported after prefix {n}: {out.strip()[-200:]}'
            if p.poll() is None:
                p.kill()
                try:
                    p.wait(STOP_S)
                except subprocess.TimeoutExpired:
                    pc['abort'] = f'the daemon did not end {STOP_S} s after SIGKILL'
            # A device left by a daemon that did not stop: deleted by the daemon's own command.
            run(in_boot(boot, [self.a.skyzfsd, 'detach', '--dir', vol, '--run-dir', run_dir]), 60)
            pc['said'] = rd.said(err_path, 3)
            shutil.rmtree(run_dir, ignore_errors=True)
            if os.path.exists(boot):
                os.unlink(boot)
            shutil.rmtree(os.path.join(pdir, 'nodeb', 'img'), ignore_errors=True)

    def _steps(self, p, vol, run_dir, pdir, out_path, err_path, hooks, pc, state):
        n = pc['n']
        t0 = time.monotonic()
        dev = None
        while time.monotonic() - t0 < rd.READY_S:
            with open(out_path) as f:
                dev = rd.ready_device(f.read())
            if dev and os.path.exists(dev[0]):
                break
            if p.poll() is not None:
                return 'start', f'exit {p.returncode} before it was ready: {rd.said(err_path)}'
            time.sleep(0.05)
        else:
            return 'start', f'neither ready nor ended {rd.READY_S} s after it was started: {rd.said(err_path)}'
        pc['t_start'] = time.monotonic() - t0
        st = self.status(vol, run_dir, state['boot'])
        with open(os.path.join(pdir, 'status-start.txt'), 'w') as f:
            f.write(''.join(f'{k} {v}\n' for k, v in st.items()))
        if not counters_read(st):
            return 'rig: status', f'the status at the start gave no counters: {status_said(st)}'
        pc['cut_state'] = st.get('cut_state', 'not said')
        pc['intent_state'] = st.get('intent_state', 'not said')
        pc['named_at_start'] = st.get('intent_named_at_start', 'not said')
        pc['regions'] = st.get('intent_regions', 'not said')
        # The pool, writable, as an operator would import it after the reboot.
        t1 = time.monotonic()
        rc_, out, _ = run(['zpool', 'import', '-d', dev[0], '-o', 'cachefile=none', '-R', self.alt, POOL], IMPORT_S)
        if rc_ in (124, 127):
            return rd.rc.stage('import', rc_), out.strip()[-300:]
        if rc_:
            return 'import', f'{out.strip()[-300:]}; the daemon said: {rd.said(err_path)}'
        state['imported'] = True
        pc['t_import'] = time.monotonic() - t1
        root = os.path.join(self.alt, self.a.pool_mnt.lstrip('/'))
        due = due_files(self.records, n)
        if due > len(self.manifest):
            raise RigError(f'prefix {n} makes {due} files due and the manifest has {len(self.manifest)}')
        want = self.manifest[:due]
        have = {}
        for name, _ in want:
            path = os.path.join(root, name)
            have[name] = sha256_of(path) if os.path.isfile(path) else None
        ok, detail = files_verdict(have, want)
        pc['due'] = due
        if not ok:
            return 'files', detail
        # The node goes on: a new file, then T published by the stand-in.
        with open(os.path.join(root, f'pc-after-{n}'), 'wb') as f:
            f.write(os.urandom(256 << 10))
            f.flush()
            os.fsync(f.fileno())
        t = pc['T'] = f'pc-{n}' + ('-ctl' if CTL_HOOK in hooks else '')
        manifest = os.path.join(pdir, 'manifest')
        t1 = time.monotonic()
        rc_, out, _ = run(['python3', '-I', os.path.join(HERE, 'publish_agent.py'), 'flow', self.a.skyzfsd, vol,
                           run_dir, os.path.join(pdir, 'agent.tsv'), POOL, t, '--sync', '--limit-s',
                           str(PUBLISH_S), '--manifest-out', manifest], PUBLISH_S + 120)
        pc['t_publish'] = time.monotonic() - t1
        end = out.strip().splitlines()[-1] if out.strip() else ''
        with open(os.path.join(pdir, 'publish.out'), 'w') as f:
            f.write(out)
        if rc_ == 2 or rc_ in (124, 127):
            raise RigError(f'the stand-in agent at prefix {n}: exit {rc_}: {out.strip()[-300:]}')
        if rc_ or not end.startswith('done '):
            return 'publish', f'{end or out.strip()[-200:]}; the daemon said: {rd.said(err_path)}'
        st = self.status(vol, run_dir, state['boot'])
        with open(os.path.join(pdir, 'status-published.txt'), 'w') as f:
            f.write(''.join(f'{k} {v}\n' for k, v in st.items()))
        if not counters_read(st):
            return 'rig: status', f'the status after the publish gave no counters: {status_said(st)}'
        pc['rule'] = st.get('upload_rule', 'not said')
        pc['uploaded'] = st.get('uploaded', 'not said')
        pc['uploaded_whole'] = st.get('uploaded_whole', 'not said')
        rc_, out, _ = run(['zpool', 'export', POOL], 120)
        if rc_:
            return 'export', out.strip()[-300:]
        state['imported'] = False
        with open(manifest) as f:
            want_b = nodeb_check.read_sums(f.read())
        t1 = time.monotonic()
        seen = nodeb_check.NodeB(pdir, None).verify(self.a.volume_name, f'snap/{t}', t, want_b, damaged=False)
        pc['t_nodeb'] = time.monotonic() - t1
        pc['nodeb'] = seen.text()
        if seen.failed():
            return 'node B', seen.text()
        t1 = time.monotonic()
        p.send_signal(signal.SIGTERM)
        try:
            code = p.wait(STOP_S)
        except subprocess.TimeoutExpired:
            return 'stop', f'not ended {STOP_S} s after SIGTERM: {rd.said(err_path)}'
        pc['t_stop'] = time.monotonic() - t1
        if code != 0:
            return 'stop', f'exit {code} after SIGTERM: {rd.said(err_path)}'
        return None, ''


def one(pc, n, kind, hooks=()):
    """One prefix -> its result."""
    res = {'n': n, 'kind': kind}
    failed, detail, info = pc.make(n, os.devnull, hooks)
    res.update(info)
    res['ok'] = failed is None
    if failed:
        res['failed'], res['detail'] = failed, detail
        if failed.startswith('rig:') or failed not in JUDGED + ('volume mount',):
            raise RigError(f'prefix {n}: {failed}: {detail}')
    if res.get('abort'):
        raise RigError(f"prefix {n}: {res['abort']}")
    return res


def judge(results, ctl, counts, premises):
    """-> (lines [(key, verdict, basis, text)], exit code)."""
    lines = []
    code = 0
    for key, ok, text in premises:
        lines.append((key, 'ok' if ok else 'ERROR', 'rig', text))
        if not ok:
            code = 2
    # The sync marks and the end are mark records of the log, not flush
    # boundaries: a prefix there is checked beside the flush boundaries.
    at_flush = sum(1 for r in results if r['kind'] in ('first flush', 'flush'))
    lines.append(('obs_prefixes', 'INFO', 'rig',
                  f"{len(results)} prefixes checked: {at_flush} of the {counts['flushes']} flush boundaries "
                  f"in the interval and {len(results) - at_flush} marks (each sync, the end) "
                  f"(budget {counts['budget']}); kinds: "
                  + ', '.join(f'{k} {sum(1 for r in results if r["kind"] == k)}'
                              for k in ('first flush', 'sync', 'flush', 'end'))))
    bad = [r for r in results if not r['ok']]
    if not results:
        lines.append(('pin_every_prefix', 'ERROR', 'rig', 'no prefix was checked'))
        code = 2
    elif bad:
        lines.append(('pin_every_prefix', 'FAILED', 'server',
                      f'{len(bad)} of {len(results)} prefixes failed; first: prefix {bad[0]["n"]} at '
                      f'{bad[0]["failed"]}: {bad[0].get("detail", "")}'))
        code = max(code, 1)
    else:
        lines.append(('pin_every_prefix', 'ok', 'server',
                      f'{len(results)} prefixes: each started, imported with its files, published T, '
                      'node B found snap/T whole, stopped 0'))
    took = sum(1 for r in results if r.get('intent_state') == 'taken_up')
    began = sum(1 for r in results if r.get('intent_state') == 'begun')
    delta = sum(1 for r in results if r.get('rule') == 'delta')
    whole = sum(1 for r in results if r.get('rule') == 'whole')
    lines.append(('obs_rules', 'INFO', 'server',
                  f'starts that took the intent map up {took}, began one anew {began}; '
                  f'last commit by rule: delta {delta}, whole {whole}'))
    if ctl is None:
        lines.append(('ctl_map', 'ERROR', 'rig',
                      'not built: no checked prefix took the map up and committed deltas only'))
        code = 2
    else:
        verdict, as_must, text = control_verdict(ctl)
        if as_must is None:
            lines.append(('ctl_map', 'ERROR', 'rig', f"not built at prefix {ctl['n']}: {text}"))
            code = 2
        elif as_must:
            lines.append(('ctl_map', 'CAUGHT', 'check', f"prefix {ctl['n']}: {text}"))
        else:
            lines.append(('ctl_map', 'MISSED', 'check', f"prefix {ctl['n']}: {text}"))
            code = max(code, 1)
    return lines, code


def table(results):
    rows = ['| prefix | kind | files due | intent map | named at start | rule | uploaded (whole) | result | seconds |',
            '|---|---|---|---|---|---|---|---|---|']
    for r in results:
        secs = sum(r.get(k, 0) for k in ('t_advance', 't_make'))
        rows.append(f"| {r['n']} | {r['kind']} | {r.get('due', '')} | {r.get('intent_state', '')} | "
                    f"{r.get('named_at_start', '')} | {r.get('rule', '')} | "
                    f"{r.get('uploaded', '')} ({r.get('uploaded_whole', '')}) | "
                    f"{'ok' if r['ok'] else 'FAILED at ' + r['failed'] + ': ' + r.get('detail', '')[:200]} | "
                    f"{secs:.0f} |")
    return rows


def recording_premises(work):
    """The recording's status reads -> [(key, ok, text)]."""
    def st(name):
        try:
            with open(os.path.join(work, name)) as f:
                return read_status(f.read())
        except OSError:
            return {}
    frozen, end = st('status-frozen.txt'), st('status-end.txt')

    def num(d, k):
        v = d.get(k, '')
        return int(v) if v.isdigit() else None
    up, upe = num(frozen, 'uploaded'), num(end, 'uploaded')
    out = [('premise_delta', bool(up and up >= 2 and frozen.get('upload_rule') == 'delta'),
            f"at the freeze: uploaded {frozen.get('uploaded', 'not said')}, the last by rule "
            f"{frozen.get('upload_rule', 'not said')} (a delta after the seed is wanted)")]
    c0, c1 = num(frozen, 'cuts'), num(end, 'cuts')
    out.append(('premise_held', up is not None and upe == up and c0 is not None and c1 is not None and c1 > c0,
                f"the interval: cuts {frozen.get('cuts', '?')} to {end.get('cuts', '?')}, uploaded "
                f"{frozen.get('uploaded', '?')} to {end.get('uploaded', '?')} (cuts taken, none committed)"))
    return out


def main(argv=None):
    ap = argparse.ArgumentParser()
    for k in ('work', 'out', 'log', 'base', 'skyzfsd', 'volume', 'volume-name', 'holder', 's3-data', 's3-frozen',
              's3-down', 's3-up', 'pool-mnt'):
        ap.add_argument('--' + k, required=True)
    ap.add_argument('--budget', default=str(BUDGET))
    ap.add_argument('--serve-arg', action='append', default=[])
    a = ap.parse_args(argv)
    if a.budget != 'full' and not (a.budget.isdigit() and int(a.budget) >= 1):
        print(f'budget is a number of prefixes or full: {a.budget}', file=sys.stderr)
        return 64
    a.discard = 'zero'
    a.mount_opts = None
    os.makedirs(a.out, exist_ok=True)
    results, ctl, lines, code = [], None, [], 2
    try:
        idx = logwrites.index(a.log, 0)
        records = idx['records']
        with open(os.path.join(a.work, 'manifest')) as f:
            manifest = read_manifest(f.read())
        plan, flushes = interval_plan(records, a.budget)
        counts = {'flushes': len(flushes), 'budget': a.budget, 'records': len(records)}
        premises = recording_premises(a.work)
        premises.append(('premise_interval', bool(flushes),
                         f'{len(flushes)} flush boundaries between the freeze (prefix {mark_at(records, FREEZE)}) '
                         f'and the end (prefix {mark_at(records, END)})'))
        pc = PowerCut(a, idx, records, manifest)
        pc.reset()
        if all(ok for _, ok, _ in premises):
            for n, kind in plan:
                print(f'[{time.strftime("%H:%M:%S")}] prefix {n} ({kind})', file=sys.stderr, flush=True)
                results.append(one(pc, n, kind))
            at = choose_control(results)
            if at is not None:
                print(f'[{time.strftime("%H:%M:%S")}] ctl_map at prefix {at}', file=sys.stderr, flush=True)
                pc.reset()
                ctl = one(pc, at, 'control', (CTL_HOOK,))
        lines, code = judge(results, ctl, counts, premises)
    except RigError as e:
        lines.append(('rig', 'ERROR', 'rig', str(e)))
        code = 2
    except Exception as e:  # noqa: BLE001 - the rig's own fault, said as such
        traceback.print_exc()
        lines.append(('rig', 'ERROR', 'rig', f'{type(e).__name__}: {e}'))
        code = 2
    with open(os.path.join(a.out, 'results.tsv'), 'w') as f:
        for key, v, basis, text in lines:
            f.write(f'{key}\t{v}\t{basis}\t{text}\n')
    with open(os.path.join(a.out, 'prefixes.json'), 'w') as f:
        json.dump({'results': results, 'control': ctl}, f, indent=1, default=str)
    head = {0: 'every line holds', 1: 'a verdict against the daemon', 2: "the rig's own error, not a verdict"}[code]
    md = [f'## Power cut inside an interval, through skyzfsd with uploads: {head}', '',
          '| line | verdict | basis | what |', '|---|---|---|---|']
    md += [f'| {k} | {v} | {b} | {t} |' for k, v, b, t in lines]
    md += ['', '### The prefixes', ''] + table(results)
    if ctl:
        md += ['', '### The control', ''] + table([ctl])
    with open(os.path.join(a.out, 'summary.md'), 'w') as f:
        f.write('\n'.join(md) + '\n')
    for k, v, b, t in lines:
        print(f'{k}: {v}: [{b}] {t}')
    return code


if __name__ == '__main__':
    sys.exit(main())
