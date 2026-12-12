#!/usr/bin/env python3
"""The cache rig's course ckevict (M3.8; docs/skyzfs-m3-notes.md,
"M3.8: design note", item 6, steps 4b and 4c, and the rig plan, item 7,
"Kill points"): a bounded `cache` volume killed by its own hook at each
point of an eviction (`serve --kill-at-evict POINT:1`: mark, page, sync,
punch), served again on the same volume, and every block read back
against the round's record, taken in the armed serve just before its
eviction was allowed; then the control, the same round under
`serve --plant punch-first`.

Usage: cache_kevict_check.py NAME DIR LOG BASE DEV_BYTES
       cache_kevict_check.py --read DEVICE OUT [CHUNK...] [--no-direct]
       cache_kevict_check.py --fill-zeros DEVICE OUT [--no-direct]

Called by cache_check.py (the cache rig's CUT_CHECK) for ckevict. What
the course recorded is in DIR/k (cache-kevict-record.sh says each file).
The lines, each `KEY VERDICT DETAIL` in DIR/results.tsv. A file the
course should have left and did not is ERROR (the rig's), never a pass.

`--read` is the course's reader: DEVICE read by O_DIRECT (so that no
page the kernel cached from an earlier server is read again), 1 MiB at
a time, every chunk or the CHUNKs given, into OUT: a line
`C INDEX SHA256 ZEROS` a chunk read whole (ZEROS: a hex number whose bit
J is set where the chunk's block J is all zeros), then
`end BYTES STATUS` (STATUS `ok`, or the error that stopped the read).
`--fill-zeros` is the seed's: every chunk of DEVICE that reads all zeros
and holds no label (the first and the last LABEL bytes) written with
random bytes by O_DIRECT, then synced: a line `F INDEX` each, then
`end BYTES STATUS` (the bytes read). An all-zero 1 MiB chunk holds
nothing a pool reads: a block the pool wrote holds its data or a
compressed form of it, and the seed's pool writes random files.
`--no-direct` is for the tests (tmpfs has no O_DIRECT).

The lines:
- hooks: WAITING where the daemon's help offers no --kill-at-evict or no
  --plant punch-first (hooks.txt), and then no other line. Its detail
  says whether the armed serves, the control's beside punch-first, ran
  under --plant no-start-check (start-plant.txt, #267).
- seed_fill (INFO): the seed's chunks filled (seed-fill.tsv); ERROR
  where it is missing or did not end ok.
- record: the first record was read whole (every chunk of DEV_BYTES,
  `end ... ok`, status 0); a read that failed is FAILED (serve 1 had no
  kill).
- base_not_zeros: at least BASE_MIN of the first record's blocks are
  not zeros (the seed's free blocks hold zpool initialize's pattern and
  its zero chunks were filled), else ERROR: zeros read back would then
  show nothing.
- evicted_before (INFO): serve 1's cache_evicted after the record.

For each round P of POINTS:
- P_fill: the armed serve's whole read before the store went down was
  whole (P-fill.tsv), so that every block was present; FAILED where it
  stopped on the device's error.
- P_record: the round's record (P-record.tsv), read with the store down,
  whole; FAILED where it stopped on the device's error (every block was
  present: the read needed nothing from the store); ERROR where fewer
  than BASE_MIN of its blocks are not zeros. The round's reads are held
  against it, not against the first record: the nudges wrote since.
- P_told (INFO): the armed serve's upload_eviction and cache_evicted at
  the record (status-P-record.txt): not_told and 0 where the premise
  holds, so that the store's return is what lets its eviction begin.
- P_reached: the armed serve said the hook's line for `P:1` on standard
  error (HOOK_LINE) and ended with status 137 (SIGKILL); FAILED where the
  line or the status is another, or the rig had to kill it (P-kill.tsv
  `rig`) with eviction allowed (status-P-rig.txt `upload_eviction
  allowed`); ERROR where the rig killed it and eviction was never
  allowed: the premise did not hold.
- P_ready: the restart came ready and its status says `state serving`;
  FAILED where the course recorded P_daemon_ready.
- P_status_version: the restart's status_version is at least
  STATUS_VERSION (25: cache_evicted and cache_passes; 26, #264, read the
  same).
- P_restart: the restart said the no-evict plant's line
  (RESTART_PLANT_LINE) and its cache_evicted just before the named read
  (P-prenamed.txt) and after the whole read (P-after.txt) is 0; ERROR
  otherwise: a pass of its own could have
  evicted a chunk the kill left wrong and fetched it whole before the rig
  read it.
- P_named: the chunks the hook's line names (mark's batch, punch's
  chunk; page and sync name none, `ok` with nothing to read) were read
  first after the restart, whole, and equal the round's record; ERROR
  where the record is zeros in one of them (the read shows nothing
  there).
- P_blocks: the whole device read after the restart (P-read.tsv), whole,
  every chunk's SHA-256 the round's record's.
- P_zeros: no block of the named or the whole read is zeros where the
  record's is not (an evicted chunk punched and still present in the
  map, design note N1).
- P_present: the present map as the restart counts it, at its start and
  after the reads (the status's keys): cache_present_blocks at most
  cache_slots_used x 256; cache_used_image at least cache_slots_used x
  256 KiB and cache_present_blocks x 4096, and at most cache_slots_used x
  1 MiB (each chunk with a slot its present bytes and at least 256 KiB).
  These are the daemon's own figures, worked out from its map: the pin
  holds its arithmetic at a start after a kill, not the map against the
  image (P_blocks, P_zeros and the control do that).
- P_cover: every block the whole read read was present at the restart's
  start or filled since: start's cache_present_blocks plus the after
  status's cache_filled at least DEV_BYTES / 4096.
- P_evicted_after: the serve after the restart, with no plant, evicted
  (cache_evicted above 0 after its nudge, P-evict.txt): the image past
  its share again, and at punch the chunks left unpunched by the kill
  are evicted again.

A read is evidence only where its reader ended by itself (status 0, or
1 where the device failed a read): a missing status, the limit (124) or
any other is ERROR, never FAILED, and so is a reader that could not open
the device (`end 0 open: ...`), so that the control is never CAUGHT on
the rig's bookkeeping. Under the plant a read that stopped on the
device's error is ERROR too: punch-first punches, it fails no read.

The pool, imported read-only after the rounds (nothing written):
- pool_import: the import returned 0.
- pool_clean: `zpool status -p` ONLINE with no error.
- pool_files: every file the writer wrote and the seed's last
  snapshot's files read back with their digests.

The control (ctl, `--plant punch-first --kill-at-evict punch:1`):
- ctl_planted: the armed serve said a line that begins with the plant's
  (PLANT_LINE; the daemon goes on `, the store breaks this rule on
  purpose`); ERROR otherwise.
- ctl_fill, ctl_record, ctl_told, ctl_reached, ctl_restart, ctl_named,
  ctl_blocks, ctl_zeros: judged as a round's, each written INFO with its
  verdict under the plant.
- ctl_punch_first: ERROR where the premise does not hold: no plant line,
  punch:1 not reached, the restart not under no-evict or with an
  eviction before the named read, a fill, record or restart that is not
  ok, or a pin ERROR (which comes before any catch). Otherwise CAUGHT where one of EXPECTED['ctl'] is FAILED under
  the plant, and FAILED where none is: the course does not see the
  defect.
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED; a
  round's armed_alive (its hook fired before the store came back) is
  ERROR where status-P-fill.txt does not say `upload_eviction not_told`.

Exit 1: a line FAILED. Exit 2: a line ERROR, none FAILED. Exit 0
otherwise.
"""
import hashlib
import mmap
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_under_check as uc  # noqa: E402

RigError = cc.RigError

COURSES = ('ckevict',)
CHUNK = 1 << 20
BLOCK = 4096
BLOCKS = CHUNK // BLOCK
ZERO = bytes(BLOCK)
POINTS = ('mark', 'page', 'sync', 'punch')
# --- The daemon's words (#251, #254). Fix them here and in
# cache-kevict-record.sh together. ---
HOOK_LINE = 'skyzfsd: test hook --kill-at-evict: killed '
PLANT = 'punch-first'
# The plants' lines begin so (serve.rs: `...: planted, the store breaks
# this rule on purpose`): a line is the plant's where it begins with it.
PLANT_LINE = f'skyzfsd: test hook --plant {PLANT}: planted'
# The control's restart serves with this plant, so that no pass of its
# own evicts the punched chunk again before the named read.
RESTART_PLANT = 'no-evict'
RESTART_PLANT_LINE = f'skyzfsd: test hook --plant {RESTART_PLANT}: planted'
STATUS_VERSION = 25
KILLED = 137
# The share of the record's blocks that must not be zeros.
BASE_MIN = 0.9
# The bytes at each end of the device that hold the labels: no chunk
# that holds any of them is filled (the daemon's LABEL_BYTES, evict.rs).
LABEL = 512 << 10
# The pins that catch the control: one of them FAILED under the plant.
EXPECTED = {'ctl': ('named', 'blocks', 'zeros')}
CTL_KEY = 'ctl_punch_first'
# The control's premise pins: each must be ok before a catch counts.
PREMISE = ('fill', 'record', 'reached', 'ready', 'restart')


# --- The reader. ---

def read_device(dev, out, chunks=None, direct=True):
    """DEV -> OUT, as the module's documentation says. Returns 0, or 1
    where the read stopped on an error (the file's end line says it)."""
    flags = os.O_RDONLY | (os.O_DIRECT if direct else 0)
    status, done = 'ok', 0
    with open(out, 'w') as fh:
        try:
            fd = os.open(dev, flags)
        except OSError as e:
            fh.write(f'end\t0\topen: {e}\n')
            return 1
        try:
            size = os.lseek(fd, 0, os.SEEK_END)
            buf = mmap.mmap(-1, CHUNK)
            view = memoryview(buf)
            which = range((size + CHUNK - 1) // CHUNK) if chunks is None else chunks
            for i in which:
                at = i * CHUNK
                want = min(CHUNK, size - at)
                if want <= 0:
                    status = f'chunk {i} is past the device\'s end ({size} bytes)'
                    break
                try:
                    got = os.preadv(fd, [view[:want]], at)
                except OSError as e:
                    status = f'chunk {i}: {e}'
                    break
                if got != want:
                    status = f'chunk {i}: {got} bytes of {want}'
                    break
                data = buf[:want]
                zeros = 0
                for j in range((want + BLOCK - 1) // BLOCK):
                    if data[j * BLOCK:(j + 1) * BLOCK] == ZERO[:min(BLOCK, want - j * BLOCK)]:
                        zeros |= 1 << j
                fh.write(f'C\t{i}\t{hashlib.sha256(data).hexdigest()}\t{zeros:x}\n')
                done += want
        finally:
            os.close(fd)
        fh.write(f'end\t{done}\t{status}\n')
    return 0 if status == 'ok' else 1


def holds_a_label(i, size):
    """Whether chunk I of a device of SIZE bytes holds label bytes."""
    return i * CHUNK < LABEL or (i + 1) * CHUNK > size - LABEL


def fill_zeros(dev, out, direct=True):
    """DEV's all-zero chunks that hold no label written with random
    bytes, as the module's documentation says. Returns 0, or 1 where it
    stopped on an error."""
    flags = os.O_RDWR | (os.O_DIRECT if direct else 0)
    status, done = 'ok', 0
    with open(out, 'w') as fh:
        try:
            fd = os.open(dev, flags)
        except OSError as e:
            fh.write(f'end\t0\topen: {e}\n')
            return 1
        try:
            size = os.lseek(fd, 0, os.SEEK_END)
            buf = mmap.mmap(-1, CHUNK)
            view = memoryview(buf)
            zero = bytes(CHUNK)
            for i in range(size // CHUNK):
                at = i * CHUNK
                try:
                    got = os.preadv(fd, [view], at)
                except OSError as e:
                    status = f'chunk {i}: {e}'
                    break
                if got != CHUNK:
                    status = f'chunk {i}: {got} bytes of {CHUNK}'
                    break
                done += got
                if holds_a_label(i, size) or buf[:] != zero:
                    continue
                buf[:] = os.urandom(CHUNK)
                try:
                    put = os.pwritev(fd, [view], at)
                except OSError as e:
                    status = f'chunk {i}: write: {e}'
                    break
                if put != CHUNK:
                    status = f'chunk {i}: {put} bytes written of {CHUNK}'
                    break
                fh.write(f'F\t{i}\n')
            if status == 'ok':
                try:
                    os.fsync(fd)
                except OSError as e:
                    status = f'fsync: {e}'
        finally:
            os.close(fd)
        fh.write(f'end\t{done}\t{status}\n')
    return 0 if status == 'ok' else 1


class Read:
    """A reader's file: chunks {index: (sha, zeros)}, the bytes and the
    status of its end line."""

    def __init__(self, text, what):
        self.chunks, self.bytes, self.status = {}, None, None
        for ln in text.splitlines():
            f = ln.split('\t')
            if f[0] == 'C' and len(f) == 4 and f[1].isdigit() and re.fullmatch(r'[0-9a-f]{64}', f[2]) \
                    and re.fullmatch(r'[0-9a-f]+', f[3]):
                if int(f[1]) in self.chunks:
                    raise RigError(f'{what}: chunk {f[1]} twice')
                self.chunks[int(f[1])] = (f[2], int(f[3], 16))
            elif f[0] == 'end' and len(f) == 3 and f[1].isdigit() and self.bytes is None:
                self.bytes, self.status = int(f[1]), f[2]
            else:
                raise RigError(f'{what}: a line that is not the reader\'s: {ln[:120]!r}')
        if self.bytes is None:
            raise RigError(f'{what}: no end line (the reader did not end)')

    def whole(self, size):
        """Whether every chunk of a device of SIZE bytes was read."""
        n = (size + CHUNK - 1) // CHUNK
        return self.status == 'ok' and self.bytes == size and sorted(self.chunks) == list(range(n))


def popcount(v):
    return bin(v).count('1')


def nonzero_blocks(rec, size):
    """The record's blocks that are not zeros, of all."""
    total = (size + BLOCK - 1) // BLOCK
    zeros = sum(popcount(z) for _, z in rec.chunks.values())
    return total - zeros, total


# --- The files. ---

class Files:
    def __init__(self, cdir):
        self.cdir = cdir

    def text(self, name):
        try:
            with open(os.path.join(self.cdir, name), errors='replace') as fh:
                return fh.read()
        except FileNotFoundError:
            return None

    def status(self, name):
        t = self.text(name)
        return None if t is None else cc.read_status(t)

    def read(self, label):
        t = self.text(f'{label}.tsv')
        return None if t is None else Read(t, f'{label}.tsv')


def number(st, key):
    v = st.get(key)
    return int(v) if v is not None and v.isdigit() else None


def hook_line(log, point):
    """The hook's line for POINT:1 in LOG, or None."""
    for ln in (log or '').splitlines():
        if ln.startswith(HOOK_LINE + f'{point}:1: '):
            return ln
    return None


def said(log, prefix):
    """Whether LOG has a line that begins with PREFIX."""
    return any(ln.startswith(prefix) for ln in (log or '').splitlines())


def named_in(line):
    """The chunks a hook's line names: mark's batch, punch's chunk."""
    if line is None:
        return []
    m = re.search(r'chunks \[([0-9, ]*)\]', line)
    if m:
        return [int(x) for x in m.group(1).replace(',', ' ').split()]
    m = re.search(r'punched chunk (\d+)', line)
    return [int(m.group(1))] if m else []


# --- The pins. ---

def judge_whole(f, label, size, pin, what):
    """LABEL.tsv read whole -> (the read or None, (PIN, verdict, detail));
    WHAT says which read it was, for a FAILED."""
    rec, rc = f.read(label), (f.text(f'{label}.rc') or '').strip()
    if rec is None:
        return None, (pin, 'ERROR', f'no {label}.tsv')
    why = read_rc(f, label)
    if why:
        return None, (pin, 'ERROR', why)
    if rc != '0' or not rec.whole(size):
        return None, (pin, 'FAILED', f'{what} ended {rc or "?"}: {rec.bytes} of {size} bytes, {rec.status}')
    return rec, (pin, 'ok', f'{len(rec.chunks)} chunks, {rec.bytes} bytes')


def judge_record(f, size):
    return judge_whole(f, 'record', size, 'record', 'the record\'s read (serve 1, no kill)')


def judge_base(rec, size, pin='base_not_zeros'):
    good, total = nonzero_blocks(rec, size)
    if good < BASE_MIN * total:
        return pin, 'ERROR', (f'{good} of {total} blocks of the record are not zeros, under '
                              f'{BASE_MIN:.0%}: zeros read back would show nothing')
    return pin, 'ok', f'{good} of {total} blocks of the record are not zeros'


def judge_round_record(f, label, size):
    """The round's fill and record -> (its record or None, [lines])."""
    _, fill = judge_whole(f, f'{label}-fill', size, 'fill', 'the armed serve\'s fill (the store up)')
    rec, line = judge_whole(f, f'{label}-record', size, 'record',
                            'the round\'s record (the store down, every block present)')
    if rec is not None:
        b = judge_base(rec, size, 'record')
        if b[1] != 'ok':
            rec, line = None, b
        else:
            line = ('record', 'ok', f'{line[2]}; {b[2]}')
    st = f.status(f'status-{label}-record.txt')
    told = ('told', 'INFO', 'no status at the record' if st is None else
            f'at the record: upload_eviction {st.get("upload_eviction")}, cache_evicted {st.get("cache_evicted")}')
    return rec, [fill, line, told]


def judge_seed_fill(f):
    t = f.text('seed-fill.tsv')
    if t is None:
        return 'seed_fill', 'ERROR', 'no seed-fill.tsv: the seed\'s zero chunks were not filled'
    filled, end = [], None
    for ln in t.splitlines():
        r = ln.split('\t')
        if r[0] == 'F' and len(r) == 2 and r[1].isdigit() and end is None:
            filled.append(r[1])
        elif r[0] == 'end' and len(r) == 3 and end is None:
            end = r[2]
        else:
            raise RigError(f'seed-fill.tsv: a line that is not the filler\'s: {ln[:120]!r}')
    if end != 'ok':
        return 'seed_fill', 'ERROR', f'the seed\'s fill did not end ok: {end}'
    return 'seed_fill', 'INFO', f'{len(filled)} chunks of zeros filled: {" ".join(filled[:16])}'


def judge_reached(f, label, point):
    kill, log = f.text(f'{label}-kill.tsv'), f.text(f'{label}-armed.log')
    if kill is None or log is None:
        return 'reached', 'ERROR', f'no {label}-kill.tsv or {label}-armed.log'
    k = kill.strip().split('\t')
    if len(k) != 3:
        raise RigError(f'{label}-kill.tsv: not status, how, ms: {kill.strip()!r}')
    rc, how = k[0], k[1]
    line = hook_line(log, point)
    if how == 'rig':
        # The premise: the uploader's check had allowed eviction by the
        # time the rig killed it (status-LABEL-rig.txt); else the rig's
        # case was not reached (a backoff past KEV_KILL_S, say).
        st = f.status(f'status-{label}-rig.txt')
        told = None if st is None else st.get('upload_eviction')
        if told != 'allowed':
            return 'reached', 'ERROR', (f'{point}:1 was not reached and the rig killed the armed serve (status {rc}), '
                                        f'but its upload_eviction was {told} then: the check never allowed eviction, '
                                        'the premise did not hold')
        return 'reached', 'FAILED', (f'{point}:1 was not reached with eviction allowed: the rig killed the armed '
                                     f'serve (status {rc}), upload_state {st.get("upload_state")}, cache_evicted '
                                     f'{st.get("cache_evicted")}')
    if line is None:
        return 'reached', 'FAILED', f'the armed serve ended ({how}, status {rc}) with no line of the hook at {point}:1'
    if rc != str(KILLED):
        return 'reached', 'FAILED', f'the hook said {cc.flat(line)[:160]}, and the serve ended {rc}, not {KILLED}'
    return 'reached', 'ok', f'{how}, {k[2]} ms after the store came back: {cc.flat(line)[len(HOOK_LINE):][:200]}'


def judge_ready(f, label, verdicts):
    if any(p == f'{label}_daemon_ready' for p, _ in verdicts):
        return 'ready', 'FAILED', next(w for p, w in verdicts if p == f'{label}_daemon_ready')
    st = f.status(f'{label}-start.txt')
    if st is None:
        return 'ready', 'ERROR', f'no {label}-start.txt: the restart was not reached'
    if st.get('state') != 'serving':
        return 'ready', 'FAILED', f'the restart\'s status says state {st.get("state")}'
    return 'ready', 'ok', 'the restart came ready, state serving'


def judge_version(f, label):
    st = f.status(f'{label}-start.txt')
    if st is None:
        return 'status_version', 'ERROR', f'no {label}-start.txt'
    v = number(st, 'status_version')
    if v is None or v < STATUS_VERSION:
        return 'status_version', 'FAILED', f'status_version {st.get("status_version")}, not {STATUS_VERSION} or more'
    return 'status_version', 'ok', f'status_version {v}'


def compare(rec, got, chunks):
    """CHUNKS of GOT against the record -> (differ, zero blocks, record zeros there)."""
    differ, zeros = [], 0
    for i in chunks:
        want, have = rec.chunks.get(i), got.chunks.get(i)
        if want is None or have is None:
            differ.append(i)
            continue
        if want[0] != have[0]:
            differ.append(i)
        zeros += popcount(have[1] & ~want[1])
    return differ, zeros


def read_rc(f, label):
    """LABEL.rc -> None where the reader ended by itself (0: whole, 1:
    stopped on the device's error), else why the read is no evidence:
    a missing status, the limit (124) or any other end is the rig's."""
    rc = f.text(f'{label}.rc')
    if rc is None:
        return f'no {label}.rc: the read\'s end was not recorded'
    rc = rc.strip()
    if rc == '124':
        return f'{label}\'s read did not end in its limit'
    if rc not in ('0', '1'):
        return f'{label}\'s reader ended {rc!r}, not 0 or 1'
    t = f.text(f'{label}.tsv') or ''
    if any(ln.startswith('end\t0\topen: ') for ln in t.splitlines()):
        return f'{label}\'s reader could not open the device: no read was issued'
    return None


def judge_named(f, rec, label, point):
    line = hook_line(f.text(f'{label}-armed.log'), point)
    named = named_in(line)
    if line is None:
        return 'named', 'ERROR', 'no line of the hook: no chunk named'
    if point in ('page', 'sync'):
        return 'named', 'ok', f'{point}\'s line names no chunk'
    if not named:
        return 'named', 'ERROR', f'the hook\'s line at {point} names no chunk: {cc.flat(line)[:160]}'
    got, rc = f.read(f'{label}-named'), (f.text(f'{label}-named.rc') or '').strip()
    if got is None:
        return 'named', 'ERROR', f'no {label}-named.tsv'
    why = read_rc(f, f'{label}-named')
    if why:
        return 'named', 'ERROR', why
    empty = [i for i in named if i in rec.chunks and rec.chunks[i][1] == (1 << BLOCKS) - 1]
    if empty:
        return 'named', 'ERROR', f'the record is zeros in chunk {" ".join(map(str, empty))}: its read shows nothing'
    missing = [i for i in named if i not in got.chunks]
    if missing or got.status != 'ok' or rc != '0':
        # Under the plant a read that stopped is no catch: punch-first
        # punches, it fails no read.
        verdict = 'ERROR' if label == 'ctl' else 'FAILED'
        return 'named', verdict, (f'chunks {" ".join(map(str, missing))} of {" ".join(map(str, named))} not read '
                                  f'whole after the restart (read {rc or "?"}: {got.status})')
    differ, zeros = compare(rec, got, named)
    if differ:
        return 'named', 'FAILED', (f'chunk {" ".join(map(str, differ))} of those the hook named differs from the '
                                   f'record after the restart, {zeros} blocks zeros where the record has data')
    return 'named', 'ok', f'chunk {" ".join(map(str, named))} as the record'


def judge_blocks(f, rec, label, size):
    got, rc = f.read(f'{label}-read'), (f.text(f'{label}-read.rc') or '').strip()
    if got is None:
        return 'blocks', 'ERROR', f'no {label}-read.tsv'
    why = read_rc(f, f'{label}-read')
    if why:
        return 'blocks', 'ERROR', f'{why} ({got.bytes} bytes read)'
    if rc != '0' or not got.whole(size):
        verdict = 'ERROR' if label == 'ctl' else 'FAILED'
        return 'blocks', verdict, (f'the read after the restart ended {rc or "?"}: {got.bytes} of {size} bytes, '
                                   f'{got.status}')
    differ, zeros = compare(rec, got, sorted(rec.chunks))
    if differ:
        return 'blocks', 'FAILED', (f'{len(differ)} chunks differ from the record after the restart '
                                    f'({" ".join(map(str, differ[:12]))}), {zeros} blocks zeros where it has data')
    return 'blocks', 'ok', f'{len(got.chunks)} chunks as the record'


def judge_zeros(f, rec, label):
    found, where = 0, []
    for part in ('named', 'read'):
        got = f.read(f'{label}-{part}')
        if got is None:
            continue
        why = read_rc(f, f'{label}-{part}')
        if why:
            return 'zeros', 'ERROR', why
        for i, (_, z) in sorted(got.chunks.items()):
            if i not in rec.chunks:
                continue
            n = popcount(z & ~rec.chunks[i][1])
            if n:
                found += n
                where.append(f'{part}:{i}')
    if f.text(f'{label}-read.tsv') is None:
        return 'zeros', 'ERROR', f'no {label}-read.tsv'
    if found:
        return 'zeros', 'FAILED', (f'{found} blocks read as zeros where the record has data, in chunks '
                                   f'{" ".join(where[:12])}')
    return 'zeros', 'ok', 'no block read as zeros where the record has data'


PRESENT_KEYS = ('cache_present_blocks', 'cache_slots_used', 'cache_used_image')


def present_wrong(st):
    """What the present map's figures in ST break, or None."""
    v = {k: number(st, k) for k in PRESENT_KEYS}
    missing = [k for k, x in v.items() if x is None]
    if missing:
        return f'no {" ".join(missing)}'
    p, s, u = v['cache_present_blocks'], v['cache_slots_used'], v['cache_used_image']
    wrong = []
    if p > s * BLOCKS:
        wrong.append(f'{p} blocks present in {s} slots of {BLOCKS}')
    if u < s * (256 << 10):
        wrong.append(f'used_image {u} under {s} slots x 256 KiB')
    if u < p * BLOCK:
        wrong.append(f'used_image {u} under {p} blocks present')
    if u > s * CHUNK:
        wrong.append(f'used_image {u} over {s} slots x 1 MiB')
    return '; '.join(wrong) or None


def judge_present(f, label):
    out = []
    for part in ('start', 'after'):
        st = f.status(f'{label}-{part}.txt')
        if st is None:
            return 'present', 'ERROR', f'no {label}-{part}.txt'
        w = present_wrong(st)
        if w:
            return 'present', 'FAILED', f'at the restart\'s {part}: {w}'
        out.append(f'{part}: {st["cache_present_blocks"]} blocks in {st["cache_slots_used"]} slots, '
                   f'used_image {st["cache_used_image"]}')
    return 'present', 'ok', '; '.join(out)


def judge_cover(f, label, size):
    a, b = f.status(f'{label}-start.txt'), f.status(f'{label}-after.txt')
    if a is None or b is None:
        return 'cover', 'ERROR', f'no {label}-start.txt or {label}-after.txt'
    p, filled = number(a, 'cache_present_blocks'), number(b, 'cache_filled')
    if p is None or filled is None:
        return 'cover', 'FAILED', 'no cache_present_blocks at the start or no cache_filled after'
    n = (size + BLOCK - 1) // BLOCK
    if p + filled < n:
        return 'cover', 'FAILED', (f'{p} blocks present at the start and {filled} filled since: {n - p - filled} of '
                                   f'the {n} read were neither')
    return 'cover', 'ok', f'{p} present at the start, {filled} filled since, of {n}'


def judge_evicted(f, label):
    st = f.status(f'{label}-evict.txt')
    if st is None:
        return 'evicted_after', 'ERROR', f'no {label}-evict.txt'
    v = number(st, 'cache_evicted')
    if v is None:
        return 'evicted_after', 'FAILED', 'no cache_evicted in the status of the serve after the restart'
    if v < 1:
        return 'evicted_after', 'FAILED', (f'cache_evicted 0 after the serve after the restart was nudged, '
                                           f'cache_passes {st.get("cache_passes")}')
    return 'evicted_after', 'ok', f'cache_evicted {v}, cache_passes {st.get("cache_passes")}'


def judge_restart(f, label):
    """The restart under no-evict, nothing evicted before its named read
    nor by the end of its whole read."""
    planted = said(f.text(f'{label}-restart.log'), RESTART_PLANT_LINE)
    evicted = evicted_before_named(f, label)
    after = f.status(f'{label}-after.txt')
    after = None if after is None else number(after, 'cache_evicted')
    if not planted:
        return 'restart', 'ERROR', (f'the restart said no `{RESTART_PLANT_LINE}...`: its own passes could evict a '
                                    'named chunk again before the rig read it')
    if evicted is None or evicted > 0:
        return 'restart', 'ERROR', (f'the restart\'s cache_evicted before the named read is {evicted}, not 0: a '
                                    'named chunk may have been evicted again and fetched whole')
    if after is None or after > 0:
        return 'restart', 'ERROR', (f'the restart\'s cache_evicted after its whole read is {after}, not 0: a pass '
                                    'during the reads may have evicted a chunk the kill left wrong and fetched it '
                                    'whole')
    return 'restart', 'ok', f'under --plant {RESTART_PLANT}, cache_evicted 0 before the named read and after the reads'


def round_lines(f, label, point, size, verdicts):
    """A round's pins, each (pin, verdict, detail) with the pin unprefixed."""
    rec, lines = judge_round_record(f, label, size)
    lines += [judge_reached(f, label, point), judge_ready(f, label, verdicts), judge_restart(f, label)]
    if label != 'ctl':
        lines.append(judge_version(f, label))
    if rec is None:
        for pin in ('named', 'blocks', 'zeros'):
            lines.append((pin, 'ERROR', 'no whole record of the round'))
    else:
        lines += [judge_named(f, rec, label, point), judge_blocks(f, rec, label, size), judge_zeros(f, rec, label)]
    if label != 'ctl':
        lines += [judge_present(f, label), judge_cover(f, label, size), judge_evicted(f, label)]
    return lines


def judge_pool(f):
    rc = f.text('ro-import.rc')
    if rc is None:
        return [('pool_import', 'ERROR', 'no ro-import.rc: the pool was not reached')]
    if rc.strip() != '0':
        return [('pool_import', 'FAILED', f'the read-only import ended {rc.strip()}: '
                                          f'{cc.flat(f.text("ro-import.out") or "")[:200]}')]
    out = [('pool_import', 'ok', 'imported read-only')]
    k, v, d = uc.judge_pool(f.text('pool-status.txt'))
    out.append((k, v, d))
    files, digests = f.text('files.tsv'), f.text('digests.tsv')
    want, got = f.text('seed-want.sha256'), f.text('seed-read.sha256')
    if files is None or digests is None or want is None or got is None:
        out.append(('pool_files', 'ERROR', 'no files.tsv, digests.tsv, seed-want.sha256 or seed-read.sha256'))
        return out
    # The writer's digests (files.tsv) are the truth: each file's GOT is
    # held against them, and a WANT that is not the writer's is the rig's.
    written = {}
    for ln in files.splitlines():
        r = ln.split('\t')
        if ln and (len(r) != 2 or r[0] in written):
            raise RigError(f'files.tsv: not NAME DIGEST, or a name twice: {ln[:120]!r}')
        if ln:
            written[r[0]] = r[1]
    names = list(written)
    bad, seen = [], set()
    for ln in digests.splitlines():
        r = ln.split('\t')
        if len(r) != 3:
            raise RigError(f'digests.tsv: not NAME WANT GOT: {ln[:120]!r}')
        if r[0] not in written or r[0] in seen or r[1] != written[r[0]]:
            raise RigError(f'digests.tsv: a row that is not the writer\'s file and digest, or twice: {ln[:120]!r}')
        seen.add(r[0])
        if r[2] != written[r[0]]:
            bad.append(r[0])
    bad += [n for n in names if n not in seen]
    w, g = cc.read_sums(want), cc.read_sums(got)
    seed_bad = sorted(n for n in w if g.get(n) != w[n])
    if not names or not w:
        out.append(('pool_files', 'ERROR', 'no file written, or the seed\'s snapshot holds none'))
    elif bad or seed_bad:
        out.append(('pool_files', 'FAILED', f'{len(bad)} of the {len(names)} files written ({" ".join(bad[:8])}) '
                                            f'and {len(seed_bad)} of the seed\'s {len(w)} ({" ".join(seed_bad[:8])}) '
                                            'not read back as written'))
    else:
        out.append(('pool_files', 'ok', f'{len(names)} files written and the seed\'s {len(w)} as written'))
    return out


def evicted_before_named(f, label):
    """The restart's cache_evicted just before its named read
    (LABEL-prenamed.txt), or None where it was not read."""
    st = f.status(f'{label}-prenamed.txt')
    return None if st is None else number(st, 'cache_evicted')


def judge_control(lines, planted, restart_planted, evicted):
    """The control's line from its round's pins judged under the plant.
    Its premise first (the plant in force, punch:1 reached, the restart
    under no-evict and nothing evicted before the named read, no pin
    ERROR): a catch counts only on a round whose evidence is whole."""
    caught = [p for p, v, _ in lines if v == 'FAILED' and p in EXPECTED['ctl']]
    reached = next((v for p, v, _ in lines if p == 'reached'), None)
    if not planted:
        return CTL_KEY, 'ERROR', f'the armed serve said no `{PLANT_LINE}...`: the plant was not in force'
    if reached != 'ok':
        return CTL_KEY, 'ERROR', 'the plant\'s round did not reach punch:1: the control shows nothing either way'
    if not restart_planted:
        return CTL_KEY, 'ERROR', (f'the restart said no `{RESTART_PLANT_LINE}...`: its own passes could evict the '
                                  'punched chunk before the named read')
    if evicted is None or evicted > 0:
        return CTL_KEY, 'ERROR', (f'the restart\'s cache_evicted before the named read is {evicted}, not 0: the '
                                  'punched chunk may have been evicted again, the control shows nothing either way')
    # The round's preparation and restart: a fill, record or restart that
    # is not whole is no premise for a catch (Codex on 5678f86).
    unready = [p for p, v, _ in lines if p in PREMISE and v != 'ok']
    if unready:
        return CTL_KEY, 'ERROR', (f'{" ".join(unready)} not ok under the plant: the control shows nothing '
                                  'either way')
    errors = [p for p, v, _ in lines if v == 'ERROR']
    if errors:
        return CTL_KEY, 'ERROR', (f'{" ".join(errors)} read ERROR under the plant: the control shows nothing '
                                  'either way')
    if caught:
        return CTL_KEY, 'CAUGHT', f'--plant {PLANT} caught by {" ".join("ctl_" + p for p in caught)}'
    return CTL_KEY, 'FAILED', (f'--plant {PLANT} caught by none of {" ".join(EXPECTED["ctl"])}: the course does '
                               'not see a chunk punched before the map knows it')


def course_line(f, pin, what):
    """A verdict the course recorded: FAILED, but a round's armed_alive
    only where eviction was not allowed after the fill
    (status-LABEL-fill.txt says not_told): a pass before the store came
    back is then the daemon's; otherwise a check before it (a cut taken
    at the start) may have allowed it, and it is the rig's case not
    reached (ERROR)."""
    if pin.endswith('_armed_alive'):
        st = f.status(f'status-{pin.removesuffix("_armed_alive")}-fill.txt')
        told = None if st is None else st.get('upload_eviction')
        if told != 'not_told':
            return (f'course_{pin}', 'ERROR', f'{what} (but upload_eviction after the fill was {told}, not '
                                              'not_told: eviction may have been allowed before the store went down)')
    return f'course_{pin}', 'FAILED', what


def judge(rdir, size, rep):
    f = Files(os.path.join(rdir, 'k'))
    hooks = f.text('hooks.txt')
    if hooks is None:
        raise RigError('no k/hooks.txt: the course did not begin')
    if hooks.strip() != 'ok':
        rep.put('hooks', 'WAITING', f'this daemon\'s help offers no {hooks.strip().removeprefix("missing ")}: '
                                    'the course waits for it')
        return
    rep.put('hooks', 'ok', '--kill-at-evict and --plant punch-first offered; the armed serves, the control\'s '
                           'beside punch-first: '
                           + cc.start_plant_said(f.text('start-plant.txt')))
    rep.put(*judge_seed_fill(f))
    verdicts = cc.read_verdicts(f.text('verdicts.tsv') or '')
    rec, line = judge_record(f, size)
    rep.put(*line)
    if rec is not None:
        rep.put(*judge_base(rec, size))
    st = f.status('status-record.txt') or {}
    rep.put('evicted_before', 'INFO', f'serve 1: cache_evicted {st.get("cache_evicted")}, '
                                      f'cache_passes {st.get("cache_passes")}')
    rounds = {}
    for ln in (f.text('rounds.tsv') or '').splitlines():
        r = ln.split('\t')
        if len(r) != 3:
            raise RigError(f'rounds.tsv: not LABEL POINT PLANT: {ln[:120]!r}')
        rounds[r[0]] = (r[1], r[2])
    for p in POINTS:
        if p not in rounds:
            rep.put(f'{p}_round', 'ERROR', 'the round did not run (the course ended before it)')
            continue
        if rounds[p] != (p, '-'):
            raise RigError(f'rounds.tsv: round {p} ran as {rounds[p]}')
        for pin, v, d in round_lines(f, p, p, size, verdicts):
            rep.put(f'{p}_{pin}', v, d)
    for k, v, d in judge_pool(f):
        rep.put(k, v, d)
    if 'ctl' not in rounds:
        rep.put(CTL_KEY, 'ERROR', 'the control\'s round did not run (the course ended before it)')
    else:
        if rounds['ctl'] != ('punch', PLANT):
            raise RigError(f'rounds.tsv: the control ran as {rounds["ctl"]}')
        planted = said(f.text('ctl-armed.log'), PLANT_LINE)
        rep.put('ctl_planted', 'ok' if planted else 'ERROR',
                'the plant\'s line said' if planted else f'no `{PLANT_LINE}...` on the armed serve\'s standard error')
        restart_planted = said(f.text('ctl-restart.log'), RESTART_PLANT_LINE)
        evicted = evicted_before_named(f, 'ctl')
        lines = round_lines(f, 'ctl', 'punch', size, verdicts)
        for pin, v, d in lines:
            rep.put(f'ctl_{pin}', 'INFO', f'{v} under the plant: {d}')
        rep.put(*judge_control(lines, planted, restart_planted, evicted))
    for pin, what in verdicts:
        rep.put(*course_line(f, pin, what))


def reader(argv):
    direct = '--no-direct' not in argv
    args = [a for a in argv if a != '--no-direct']
    if len(args) < 2 or not all(a.isdigit() for a in args[2:]):
        sys.exit(__doc__)
    chunks = [int(a) for a in args[2:]] or None
    return read_device(args[0], args[1], chunks, direct)


def filler(argv):
    direct = '--no-direct' not in argv
    args = [a for a in argv if a != '--no-direct']
    if len(args) != 2:
        sys.exit(__doc__)
    return fill_zeros(args[0], args[1], direct)


def main():
    if len(sys.argv) >= 2 and sys.argv[1] == '--read':
        return reader(sys.argv[2:])
    if len(sys.argv) >= 2 and sys.argv[1] == '--fill-zeros':
        return filler(sys.argv[2:])
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a course of cache-kevict-record.sh: {name}')
        if not sys.argv[5].isdigit():
            raise RigError(f'DEV_BYTES is not a number: {sys.argv[5]!r}')
        judge(rdir, int(sys.argv[5]), rep)
    except RigError as e:
        rep.put('rig_error', 'ERROR', str(e))
    except Exception as e:  # noqa: BLE001 -- anything else is the rig's too, not a verdict
        rep.put('rig_error', 'ERROR', f'{type(e).__name__}: {e}')
    rep.put('time', 'INFO', f'{time.monotonic() - t0:.0f} s')
    with open(os.path.join(rdir, 'results.tsv'), 'a') as fh:
        fh.write(''.join(ln + '\n' for ln in rep.lines))
    return rep.rc


if __name__ == '__main__':
    sys.exit(main())
