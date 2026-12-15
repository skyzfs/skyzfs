#!/usr/bin/env python3
"""The cache rig's courses chyd, chydk and chydc (M3.7, hydration and
promotion of a `cache` volume; docs/skyzfs-m3-notes.md, "M3.7: as built
(PR 1 ...)" and "What testing's rigs must build for M3.7"; N2's
"Promotion (M3.7)"; the module docs of
crates/skyzfs-local/src/inplace/hydrate.rs).

Usage: cache_hyd_check.py NAME DIR LOG BASE DEV_BYTES
       cache_hyd_check.py --vfile VOLUME_DIR OUT
       cache_hyd_check.py --holes IMAGE OUT

Called by cache_check.py (the cache rig's CUT_CHECK) for chyd, chydk and
chydc. What the course recorded is in DIR/h (cache-hyd-record.sh says
each file). The lines, each `KEY VERDICT DETAIL` in DIR/results.tsv. A
file the course should have left and did not is ERROR (the rig's), never
a pass. A status that was read and lacks a key the pin reads is WAITING
(a daemon from before status version 27), never a pass; no status read
at all (an empty status file, polls with no value) is ERROR. A pin whose case rests on one
that FAILED (a count at a promotion that never came, the reads of a
restart that was refused) is INFO, `not judged`, and not ERROR: the
verdict is the pin it rests on.

`--vfile` is the course's look at a volume's directory: the volume
file's magic, version and policy (version 1 is `complete`; versions 2 and
3 hold the policy at byte 56, 0 `complete`, 1 `cache`), and the
directory's names, as `magic M`, `policy P`, `files A B ...`.
`--holes` is the look at an image: `length L`, `allocated A` (blocks x
512), then a line `hole START END` for each hole (SEEK_HOLE and
SEEK_DATA).

The lines:
- hooks: WAITING where this skyzfsd's help offers no --hydrate (or, for
  chydk and chydc, no --kill-at-promote) (hooks.txt), and then no other
  line.
- F_base (each phase F, ext4 and xfs): node B's image of head was read
  whole (F-base.tsv); ERROR otherwise. Its zero blocks are said: the seed
  fills its zero chunks, so a block that reads zeros where the base has
  data is never right.
- R_round: ERROR for each round the course should have begun and did not
  (rounds.tsv).
- R_planted: no serve of a round of chyd or chydk said a plant's line;
  in chydc the round's hydrating serve said its plant's. ERROR otherwise.
- R_vbase (rounds a and c): the volume's base, as serve 1's `skyzfsd
  volume` says it, is the head of the phase's row: every read of the
  round is held against the right base. ERROR otherwise.

Round a (R = F_a), the walk on a volume bounded at what hydration needs:
- R_bound (INFO): the least bound, what hydration needs, the bound made.
- R_cut: serve 1 committed a cut and let it go (R-drain.txt: upload_state
  idle, cuts_held 0), and head moved from the phase's row (R-row.txt):
  until a volume's first commit its intent map names every region and no
  chunk may be evicted. ERROR otherwise (the case of R_kept not reached).
  The round's reads are held against head read again after the cut
  (R-base.tsv), not the phase's base (the round is its phase's last),
  and serve 1's read where it read.
- R_rest: serve 1's read of the first chunks and the last was whole and
  its status at rest has cache_present_blocks. P, the blocks present at
  the walk's start, is serve 2's first status's cache_hydrated less its
  cache_hydrate_filled (R-s2-start.txt; serve 1's passes can evict after
  its status at rest), and not more than at rest: the blocks absent at
  the walk's start are cache_hydrate_total less P. ERROR otherwise.
- R_promoted: the status said cache_hydrate running, and then promoted
  within the limit; FAILED where it did not, or said stopped.
- R_fetched: at the promotion, cache_hydrate_total is the volume's blocks
  and cache_hydrated all of them; cache_filled (every fill of the serve,
  the walk's and the reads') is the blocks absent at the start, each
  filled once; cache_hydrate_filled is at most cache_hydrate_fetched,
  which is at most the absent blocks, and equal to them where no read
  filled a block (cache_filled = cache_hydrate_filled). The rig counts no
  GETs of the fetcher's. FAILED otherwise.
- R_file: after the promotion the volume file is version 1 (`complete`),
  present.map and volume.new are gone. FAILED otherwise.
- R_blocks: the device read whole after the promotion is, chunk for
  chunk, serve 1's read where it read (serve 1 wrote the export's labels
  after the cut, which no cut holds) and the round's base elsewhere.
  FAILED otherwise; ERROR where R_rest is not ok.
- R_kept: nothing was evicted: cache_evicted 0 in every poll and
  HY_SETTLE_S after the promotion, cache_present_blocks never fell;
  FAILED otherwise. Where nothing was, the case must have been reached:
  eviction allowed during the walk (upload_eviction allowed in a poll),
  R_cut ok, and the image at 95 % of its share at a poll of the walk
  (cache_used_image against the bound less the default bound and the
  state, from R-rest.txt), where a pass begins; ERROR otherwise.
- R_restart: the restart serves the volume as complete (cache_volume 0,
  the volume file version 1, no present.map). FAILED otherwise.
- R_restart_blocks: the device read whole in the restart is the base.
- R_zeros: every block that is zeros in the base reads zeros after the
  promotion and in the restart (N2 row 1's complete column); FAILED
  otherwise.
- R_holes (INFO): the image's length, allocated bytes and holes, and how
  many of the base's zero blocks lie in a hole of the image.

Round c (R = F_c), a write into a block while the walk's fetch of it was
under way:
- R_rest: serve 1 read every chunk but T whole, and P is every block but
  T's 256. ERROR otherwise.
- R_waiting: with object storage stopped the status said cache_hydrate
  waiting, and after the write still waiting with cache_hydrate_fetched
  above 0 and cache_hydrate_filled 0: the write landed while the walk's
  fetch was under way. ERROR otherwise (not reached).
- R_promoted: once storage was back, promoted within the limit.
- R_write_wins: the write was taken (status 0) and block T_BLOCK of chunk
  T, read after the promotion, holds the written bytes; FAILED otherwise.
- R_blocks: chunk T's other blocks are the base's, and every other chunk
  of the whole read is the base's. FAILED otherwise.
- R_restart: the restart serves it as complete and chunk T and the whole
  read are as after the promotion. FAILED otherwise.

A kill round (R = F_P, P each of new, rename, sync, remove):
- R_reached: the armed serve said the hook's line for P and ended with
  137; ERROR otherwise (the point was not reached).
- R_killed (INFO): what the kill left: the volume file, the directory.
- R_restart: the restart in the same boot served the volume; FAILED where
  it was refused.
- R_state: new: the volume file still `cache` with present.map, the
  status cache_volume 1 and every block present; rename and sync:
  `complete` (version 1), present.map removed, the restart's line of the
  stale map; remove: `complete`, no present.map, cache_volume 0. FAILED
  otherwise.
- R_blocks: the device read whole in the restart is the base.
- R_promote (new only): a serve --hydrate then promotes it with no fetch
  (cache_hydrate promoted, cache_hydrate_fetched 0), the volume file
  version 1, no present.map, no volume.new. FAILED otherwise.

The controls (chydc, phase ext4, each round under one plant): the
round's lines are written INFO with their verdict under the plant, and
the control's line reads them: WAITING where the help offers no such
plant (plant.txt `missing NAME`); ERROR where a premise of its round is
not ok or its pin is ERROR; CAUGHT where its pin is FAILED by the plant's
own rule; ERROR where its pin is FAILED for another reason; FAILED where
it is not (that pin does not see the plant):
- ctl_evicts (hydrate-evicts, round a): R_kept.
- ctl_overwrites (hydrate-overwrites, round c): R_write_wins, with the
  write ended 0 and block T_BLOCK of chunk T holding the base's bytes.
- ctl_map_first (promote-map-first, the kill at new): R_restart, refused
  with `the present map is missing or short`, and the kill having left
  no present.map.

- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.
- rig_error: the course's own error (rig-error.txt), ERROR.

Exit 1: a line FAILED. Exit 2: a line ERROR, none FAILED. Exit 0
otherwise.
"""
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_kevict_check as kc  # noqa: E402

RigError = cc.RigError

COURSES = {'chyd': 'plain', 'chydk': 'kill', 'chydc': 'planted'}
FSES = ('ext4', 'xfs')
POINTS = ('new', 'rename', 'sync', 'remove')
CHUNK = kc.CHUNK
BLOCK = kc.BLOCK
BLOCKS = kc.BLOCKS
KILLED = 137
# The block of chunk T that round c writes (cache-hyd-record.sh's HY_T_BLOCK).
T_BLOCK = 1
# --- The daemon's words (M3.7, #271). Fix them here and in
# cache-hyd-record.sh together. ---
HOOK_LINE = 'skyzfsd: test hook --kill-at-promote: killed '
STALE_LINE = 'a promoted volume\'s stale present map was removed'
# The refusal of a start whose `cache` volume has no map (present.rs).
MAP_REFUSAL = 'the present map is missing or short'
PLANT_PREFIX = 'skyzfsd: test hook --plant '
PRESENT = 'present.map'
VOLUME_NEW = 'volume.new'
# Each plant: its control's line, its round, the pin that must catch it,
# and the round's pins that must be ok before a catch counts.
CONTROLS = {
    'hydrate-evicts': ('ctl_evicts', 'a', 'kept', ('planted', 'vbase', 'cut', 'rest')),
    'hydrate-overwrites': ('ctl_overwrites', 'c', 'write_wins', ('planted', 'vbase', 'rest', 'waiting')),
    'promote-map-first': ('ctl_map_first', 'new', 'restart', ('planted', 'reached')),
}
MAGICS = {b'SKYZVOL1': 1, b'SKYZVOL2': 2, b'SKYZVOL3': 3}


class Missing(Exception):
    """A file the course should have left: the pin is ERROR."""


class Waiting(Exception):
    """A status key the pin reads is not there: the pin is WAITING."""


def number(v):
    v = (v or '').strip()
    return int(v) if v.isdigit() else None


def popcount(v):
    return bin(v).count('1')


# --- The course's tools. ---

def vfile(vdir, out):
    """VOLUME_DIR -> OUT, as the module's documentation says."""
    lines = []
    try:
        names = sorted(os.listdir(vdir))
    except OSError as e:
        names = None
        lines.append(f'error\t{e}')
    p = os.path.join(vdir, 'volume')
    magic, policy = 'none', 'none'
    if os.path.exists(p):
        with open(p, 'rb') as fh:
            b = fh.read()
        v = MAGICS.get(b[:8])
        magic = b[:8].decode('ascii', 'replace') if b else 'empty'
        if v == 1:
            policy = 'complete'
        elif v in (2, 3) and len(b) >= 60:
            policy = {0: 'complete', 1: 'cache'}.get(int.from_bytes(b[56:60], 'little'), 'unknown')
        else:
            policy = 'unknown'
    lines += [f'magic\t{magic}', f'policy\t{policy}']
    if names is not None:
        lines.append('files\t' + ' '.join(names))
    with open(out, 'w') as fh:
        fh.write(''.join(ln + '\n' for ln in lines))
    return 0


def holes(image, out):
    """IMAGE -> OUT, as the module's documentation says."""
    fd = os.open(image, os.O_RDONLY)
    try:
        st = os.fstat(fd)
        lines = [f'length\t{st.st_size}', f'allocated\t{st.st_blocks * 512}']
        at = 0
        while at < st.st_size:
            try:
                h = os.lseek(fd, at, os.SEEK_HOLE)
            except OSError:
                break
            if h >= st.st_size:
                break
            try:
                d = os.lseek(fd, h, os.SEEK_DATA)
            except OSError:
                d = st.st_size
            lines.append(f'hole\t{h}\t{d}')
            at = d
    finally:
        os.close(fd)
    with open(out, 'w') as fh:
        fh.write(''.join(ln + '\n' for ln in lines))
    return 0


# --- What the course left. ---

class Facts:
    """DIR/h, each file read when asked; None where it is missing."""

    def __init__(self, rdir):
        self.cdir = os.path.join(rdir, 'h')

    def text(self, fn):
        return cc.text(self.cdir, fn, must=False)

    def need(self, fn):
        t = self.text(fn)
        if t is None:
            raise Missing(f'no {fn}')
        return t

    def raw(self, fn):
        p = os.path.join(self.cdir, fn)
        if not os.path.exists(p):
            raise Missing(f'no {fn}')
        with open(p, 'rb') as fh:
            return fh.read()

    def status(self, fn):
        return cc.read_status(self.need(fn))

    def table(self, fn):
        out = {}
        for ln in self.need(fn).splitlines():
            k, _, v = ln.partition('\t')
            if k and k not in out:
                out[k] = v
        return out

    def read(self, label):
        """LABEL.tsv, a read of the reader's, that ended by itself."""
        rec = kc.Read(self.need(f'{label}.tsv'), f'{label}.tsv')
        why = kc.read_rc(self, label)
        if why:
            raise Missing(why)
        return rec

    def polls(self, label):
        lines = self.need(f'{label}-polls.tsv').splitlines()
        if not lines or not lines[0].startswith('ms\t'):
            raise RigError(f'{label}-polls.tsv has no header of its columns')
        head = lines[0].split('\t')
        return [dict(zip(head, ln.split('\t'))) for ln in lines[1:] if ln]

    def log_has(self, fn, words):
        return any(words in ln for ln in self.need(fn).splitlines())


def key(st, k, what):
    """ST's K as a string; Waiting where the status was read and has no such
    key, ERROR (Missing) where no status was read at all."""
    if not st:
        raise Missing(f'{what}: no status was read')
    if k not in st:
        raise Waiting(f'{what} has no {k}')
    return st[k]


def nkey(st, k, what):
    v = number(key(st, k, what))
    if v is None:
        raise Missing(f'{what}: {k} {st.get(k)!r} is not a number')
    return v


def vread(f, fn):
    """A --vfile file -> {magic, policy, files (a set)}."""
    t = f.table(fn)
    return {'magic': t.get('magic', 'none'), 'policy': t.get('policy', 'none'),
            'files': set(t.get('files', '').split())}


def complete_file(v):
    """What keeps the volume file V from saying complete with no map, or None."""
    wrong = []
    if v['magic'] != 'SKYZVOL1':
        wrong.append(f'the volume file is {v["magic"]} ({v["policy"]}), not SKYZVOL1 (complete)')
    if PRESENT in v['files']:
        wrong.append(f'{PRESENT} is there')
    return '; '.join(wrong) or None


def compare(base, got, skip=()):
    """GOT against BASE, chunk for chunk but SKIP -> (chunks that differ,
    blocks zeros where the base has data, base zero blocks not zeros)."""
    differ, zeros, unzeroed = [], 0, 0
    for i in sorted(base.chunks):
        if i in skip:
            continue
        want, have = base.chunks[i], got.chunks.get(i)
        if have is None:
            differ.append(i)
            continue
        if want[0] != have[0]:
            differ.append(i)
        zeros += popcount(have[1] & ~want[1])
        unzeroed += popcount(want[1] & ~have[1])
    return differ, zeros, unzeroed


def whole(f, label, size):
    """LABEL's read -> (the read, None) where it is whole, else (None,
    FAILED-worthy text): the reader ended by itself and its end line says
    what the device answered (an error such as EIO, fewer bytes than a
    chunk, the device's end before SIZE). A read that is no evidence (no
    end line, no status, the limit 124, the device not opened) raises
    Missing in f.read before this, and its pin is ERROR."""
    rec = f.read(label)
    rc = (f.text(f'{label}.rc') or '').strip()
    if rc != '0' or not rec.whole(size):
        return None, f'the read ended {rc}: {rec.bytes} of {size} bytes, {rec.status}'
    return rec, None


def held_to_base(f, label, base, size, what, skip=()):
    rec, why = whole(f, label, size)
    if rec is None:
        return 'FAILED', f'{what}: {why}'
    differ, zeros, _ = compare(base, rec, skip)
    if differ:
        return 'FAILED', (f'{what}: {len(differ)} chunks differ from the base ({" ".join(map(str, differ[:12]))}), '
                          f'{zeros} blocks zeros where the base has data')
    return 'ok', f'{what}: {len(rec.chunks) - len(skip)} chunks as the base'


class Round:
    """One round's lines: each pin by its short name, in order."""

    def __init__(self, label):
        self.label, self.prefix, self.lines = label, label.replace('-', '_'), []

    def put(self, pin, fn):
        try:
            verdict, detail = fn()
        except (Missing, RigError) as e:
            verdict, detail = 'ERROR', str(e)
        except Waiting as e:
            verdict, detail = 'WAITING', f'{e}: a daemon from before status version 27'
        self.lines.append((pin, verdict, detail))
        return verdict

    def keyed(self):
        return [(f'{self.prefix}_{p}', v, d) for p, v, d in self.lines]

    def verdict(self, pin):
        return next((v for p, v, _ in self.lines if p == pin), None)


# --- The phases' bases. ---

def base_line(f, fs, size):
    """F_base and the base's read (or None)."""
    try:
        rec = f.read(f'{fs}-base')
    except Missing as e:
        return (f'{fs}_base', 'ERROR', str(e)), None
    if not rec.whole(size):
        return (f'{fs}_base', 'ERROR', f'node B\'s image of head was not read whole: {rec.bytes} of {size} bytes, '
                                       f'{rec.status}'), None
    good, total = kc.nonzero_blocks(rec, size)
    return (f'{fs}_base', 'ok', f'head read whole through node B: {good} of {total} blocks not zeros'), rec


def head_of(f, fs):
    return cc.read_head(f.need(f'{fs}-row.txt'))


def judge_vbase(f, label, fs):
    t = f.need(f'{label}-volume.txt')
    m = re.search(r'\bbase=(\S+)', t)
    if not m:
        raise Missing(f'{label}-volume.txt names no base: {cc.flat(t)[:160]}')
    head = head_of(f, fs)
    if m.group(1) != head:
        return 'ERROR', f'the volume\'s base {m.group(1)} is not head {head}: the round\'s reads are not of its base'
    return 'ok', f'the volume\'s base is head {head[:16]}'


def judge_planted(f, logs, plant):
    """No plant's line in LOGS, or PLANT's in the first."""
    if plant is None:
        said = [fn for fn in logs if f.text(fn) is not None and f.log_has(fn, PLANT_PREFIX)]
        if said:
            return 'ERROR', f'{" ".join(said)} said a plant\'s line with no plant asked'
        return 'ok', 'no plant'
    line = f'{PLANT_PREFIX}{plant}: planted'
    if not f.log_has(logs[0], line):
        return 'ERROR', f'{logs[0]} did not say `{line}`: the plant may not have been planted'
    return 'ok', f'--plant {plant}'


# --- Round a. ---

def read_polls(rows, what):
    """Missing where no poll read a status at all (every value empty): only
    a status that was read and lacks a key is WAITING."""
    if not any(v for r in rows for k, v in r.items() if k != 'ms'):
        raise Missing(f'{what}: no poll of the status read one')


def words_of(rows, what):
    words = [r.get('cache_hydrate', '') for r in rows]
    if not rows:
        raise Missing(f'{what}: no poll of the status')
    read_polls(rows, what)
    if not any(words):
        raise Waiting(f'{what}\'s status')
    return words


def judge_promoted(f, label, need_running):
    rows = f.polls(label)
    words = words_of(rows, f'{label}-polls.tsv')
    w = f.table(f'{label}-wait.tsv')
    seen = ' '.join(dict.fromkeys(x for x in words if x))
    if 'stopped' in words:
        return 'FAILED', f'the promotion stopped (cache_hydrate went {seen})'
    if w.get('word') != 'promoted' or number(w.get('seconds')) is None:
        return 'FAILED', f'not promoted in {w.get("limit", "?")} s: cache_hydrate went {seen}'
    first = words.index('promoted')
    if need_running and 'running' not in words[:first]:
        return 'FAILED', f'promoted with no poll saying running before it (cache_hydrate went {seen})'
    return 'ok', f'cache_hydrate went {seen}, promoted {w["seconds"]} s on'


def judge_rest(f, label, chunks=None, size=None):
    """Serve 1's read whole (CHUNKS, or, given the device's SIZE, the first
    chunks of the device and its last, at least two) and its status at rest
    -> P, its cache_present_blocks."""
    rec = f.read(f'{label}-part')
    rc = (f.text(f'{label}-part.rc') or '').strip()
    if chunks is None:
        n = (size + CHUNK - 1) // CHUNK
        chunks = list(range(max(len(rec.chunks) - 1, 1))) + [n - 1]
    want = chunks
    if rc != '0' or rec.status != 'ok' or sorted(rec.chunks) != sorted(want):
        raise Missing(f'serve 1\'s read ended {rc}: {len(rec.chunks)} of {len(want)} chunks, {rec.status}: '
                      'the blocks absent at the walk\'s start are not known')
    st = f.status(f'{label}-rest.txt')
    p = number(st.get('cache_present_blocks'))
    if p is None:
        raise Missing(f'{label}-rest.txt: cache_present_blocks {st.get("cache_present_blocks")!r}')
    return p


def judge_fetched(f, label, size, present):
    if f.table(f'{label}-wait.tsv').get('word') != 'promoted':
        return 'INFO', 'not judged: the walk was not promoted'
    st = f.status(f'{label}-status.txt')
    what = f'{label}-status.txt'
    total, hydrated = nkey(st, 'cache_hydrate_total', what), nkey(st, 'cache_hydrated', what)
    fetched, filled = nkey(st, 'cache_hydrate_fetched', what), nkey(st, 'cache_hydrate_filled', what)
    all_filled = nkey(st, 'cache_filled', what)
    blocks = size // BLOCK
    absent = blocks - present
    said = (f'absent at the start {absent} ({blocks} less {present} present), cache_hydrate_fetched {fetched}, '
            f'cache_hydrate_filled {filled}, cache_filled {all_filled}, cache_hydrated {hydrated} of {total}')
    wrong = []
    if total != blocks or hydrated != blocks:
        wrong.append(f'not every block of {blocks} is said local')
    if all_filled != absent:
        wrong.append('the blocks filled are not the blocks absent at the start')
    if not filled <= fetched <= absent:
        wrong.append('the walk filled more than it asked for, or asked for more than was absent')
    if all_filled == filled and fetched != absent:
        wrong.append('no read filled a block, and the walk\'s fetches are not the blocks absent')
    if wrong:
        return 'FAILED', f'{"; ".join(wrong)}: {said}'
    return 'ok', said + ' (the rig counts no GETs)'


def judge_file(f, label):
    v = vread(f, f'{label}-vfile.txt')
    why = complete_file(v)
    if VOLUME_NEW in v['files']:
        why = '; '.join(x for x in (why, f'{VOLUME_NEW} is there') if x)
    if why:
        return 'FAILED', f'after the promotion: {why}'
    return 'ok', f'after the promotion the volume file is SKYZVOL1, no {PRESENT}, no {VOLUME_NEW}'


def default_bound(size):
    """The daemon's default bound of a volume of SIZE bytes (state.rs): what a
    bounded volume's share leaves out for the copies."""
    return max(size // 256, 256 << 20)


def judge_kept(f, label, size, cut):
    rows = f.polls(label)
    what = f'{label}-polls.tsv'
    words_of(rows, what)
    for k in ('cache_evicted', 'cache_present_blocks', 'upload_eviction'):
        if not any(r.get(k) for r in rows):
            raise Waiting(f'{what}\'s status has no {k}')
    if not any(r.get('upload_eviction') == 'allowed' and r.get('cache_hydrate') != 'promoted' for r in rows):
        raise Missing('eviction was never allowed while the walk went on (upload_eviction): nothing could have '
                      'been evicted, the case was not reached')
    after = f.status(f'{label}-after.txt')
    ev = [number(r.get('cache_evicted')) for r in rows] + [number(after.get('cache_evicted'))]
    present = [number(r.get('cache_present_blocks')) for r in rows if number(r.get('cache_present_blocks')) is not None]
    fell = [(a, b) for a, b in zip(present, present[1:]) if b < a]
    wrong = []
    if any(e for e in ev if e is not None):
        wrong.append(f'cache_evicted reached {max(e for e in ev if e is not None)}')
    if fell:
        wrong.append(f'cache_present_blocks fell {len(fell)} times (first {fell[0][0]} to {fell[0][1]})')
    if wrong:
        return 'FAILED', (f'{" and ".join(wrong)} on a volume that hydrates or was promoted: a block evicted that the '
                          'promotion needs')
    if cut != 'ok':
        raise Missing('no cut of the volume\'s was committed before the walk (R_cut): until one is, no chunk may be '
                      'evicted, the case was not reached')
    rest = f.status(f'{label}-rest.txt')
    bound, state = number(rest.get('cache_bound')), number(rest.get('cache_used_state'))
    if bound is None or state is None:
        raise Missing(f'{label}-rest.txt has no cache_bound or cache_used_state: the image\'s share is not known')
    share = max(bound - default_bound(size) - state, 0)
    start = share * 95 // 100
    used = [number(r.get('cache_used_image')) for r in rows if r.get('cache_hydrate') != 'promoted']
    used = [u for u in used if u is not None]
    if not used:
        raise Waiting(f'{what}\'s status has no cache_used_image')
    if max(used) < start:
        raise Missing(f'the image never reached 95 % of its share during the walk (at most {max(used)} of {share} '
                      'bytes): no pass would have begun, the case was not reached')
    return 'ok', (f'eviction allowed, the image at {max(used) * 100 // max(share, 1)} % of its share at most, '
                  f'nothing evicted in {len(rows)} polls and after the promotion, present blocks never fell '
                  f'(cache_passes {after.get("cache_passes", "missing")})')


def judge_cut(f, label, fs):
    d = f.status(f'{label}-drain.txt')
    if d.get('upload_state') != 'idle' or d.get('cuts_held') != '0':
        raise Missing(f'{label}-drain.txt: upload_state {d.get("upload_state", "missing")}, cuts_held '
                      f'{d.get("cuts_held", "missing")} after {d.get("seconds", "?")} s: no cut of the volume\'s '
                      'committed and let go')
    before, after = head_of(f, fs), cc.read_head(f.need(f'{label}-row.txt'))
    if after == before:
        raise Missing(f'head did not move ({before[:16]}): no cut of the volume\'s was committed')
    return 'ok', f'a cut committed and let go: head {before[:16]} to {after[:16]}, the round\'s base'


class Expected:
    """What a round's device must read: chunks {index: (sha, zeros)}."""

    def __init__(self, chunks):
        self.chunks = chunks


def round_base(f, label, size):
    """Round a's own base: head read again after its cut (LABEL-base), and
    where serve 1 read the device (LABEL-part), its read: serve 1 wrote
    after the cut (the export's labels), which no cut holds."""
    rec = f.read(f'{label}-base')
    if not rec.whole(size):
        raise Missing(f'node B\'s image of head after the cut was not read whole: {rec.bytes} of {size} bytes, '
                      f'{rec.status}')
    part = f.read(f'{label}-part')
    if part.status != 'ok':
        raise Missing(f'serve 1\'s read ended {part.status}')
    return Expected({**rec.chunks, **part.chunks})


def judge_restart_complete(f, status_fn, vfile_fn):
    st = f.status(status_fn)
    cv = key(st, 'cache_volume', status_fn)
    why = complete_file(vread(f, vfile_fn))
    wrong = [w for w in (why, None if cv == '0' else f'cache_volume {cv}') if w]
    if wrong:
        return 'FAILED', f'the restart: {"; ".join(wrong)}'
    return 'ok', 'the restart serves it complete: cache_volume 0, SKYZVOL1, no present.map'


def judge_zeros(f, label, base, size):
    zero = sum(popcount(z) for _, z in base.chunks.values())
    out = []
    for part in (f'{label}-read', f'{label}-restart-read'):
        rec, why = whole(f, part, size)
        if rec is None:
            return 'INFO', f'not judged: {part}: {why}'
        out.append(compare(base, rec)[2])
    if any(out):
        return 'FAILED', (f'{out[0]} after the promotion and {out[1]} in the restart of the base\'s {zero} zero '
                          'blocks do not read zeros')
    return 'ok', f'the base\'s {zero} zero blocks read zeros after the promotion and in the restart'


def judge_holes(f, label, base):
    t = f.table(f'{label}-holes.tsv') if f.text(f'{label}-holes.tsv') is not None else None
    if t is None:
        return 'INFO', f'no {label}-holes.tsv'
    spans = []
    for ln in f.need(f'{label}-holes.tsv').splitlines():
        p = ln.split('\t')
        if p[0] == 'hole' and len(p) == 3 and p[1].isdigit() and p[2].isdigit():
            spans.append((int(p[1]), int(p[2])))
    in_hole = 0
    for i, (_, z) in base.chunks.items():
        for j in range(BLOCKS):
            if z >> j & 1:
                at = (i * BLOCKS + j) * BLOCK
                in_hole += any(a <= at and at + BLOCK <= b for a, b in spans)
    return 'INFO', (f'the image: length {t.get("length", "?")}, allocated {t.get("allocated", "?")}, '
                    f'{sum(b - a for a, b in spans)} bytes in {len(spans)} holes; {in_hole} of the base\'s zero '
                    'blocks lie in a hole of the image')


def round_a(f, fs, base, size, plant):
    label = f'{fs}-a'
    r = Round(label)
    r.put('planted', lambda: judge_planted(f, [f'{label}-s2.log', f'{label}-s1.log', f'{label}-s3.log'], plant))
    r.put('vbase', lambda: judge_vbase(f, label, fs))

    def bound():
        t = f.table(f'{label}-bound.tsv')
        return 'INFO', f'least {t.get("least")}, needed {t.get("needed")}, bound {t.get("bound")}'
    r.put('bound', bound)
    r.put('cut', lambda: judge_cut(f, label, fs))
    present = []

    def rest():
        # Serve 1's passes can evict after its status at rest: the blocks
        # present at the walk's start are serve 2's first status's,
        # cache_hydrated less what the walk had filled by then.
        at_rest = judge_rest(f, label, size=size)
        what = f'{label}-s2-start.txt'
        st = f.status(what)
        start = nkey(st, 'cache_hydrated', what) - nkey(st, 'cache_hydrate_filled', what)
        if start > at_rest:
            raise Missing(f'{start} blocks present at the walk\'s start ({what}: cache_hydrated less '
                          f'cache_hydrate_filled), more than the {at_rest} at serve 1\'s rest: the blocks absent at '
                          'the walk\'s start are not known')
        present.append(start)
        return 'ok', (f'serve 1 at rest with {at_rest} blocks present, {start} at the walk\'s start (serve 2\'s '
                      'first status)')
    r.put('rest', rest)
    r.put('promoted', lambda: judge_promoted(f, label, True))
    r.put('fetched', lambda: (judge_fetched(f, label, size, present[0]) if present
                              else ('INFO', 'not judged: the blocks absent at the start are not known')))
    r.put('file', lambda: judge_file(f, label))
    # Held against head as the round's cut left it, not the phase's base,
    # and serve 1's read where it read: known only where R_rest is ok.

    def base_a():
        if r.verdict('rest') != 'ok':
            raise Missing('serve 1\'s read is not known (R_rest): what the device must read is not known')
        return round_base(f, label, size)

    r.put('blocks', lambda: held_to_base(f, f'{label}-read', base_a(), size, 'after the promotion'))
    r.put('kept', lambda: judge_kept(f, label, size, r.verdict('cut')))
    r.put('restart', lambda: judge_restart_complete(f, f'{label}-restart.txt', f'{label}-vfile-restart.txt'))
    r.put('restart_blocks', lambda: held_to_base(f, f'{label}-restart-read', base_a(), size, 'in the restart'))
    r.put('zeros', lambda: judge_zeros(f, label, base_a(), size))
    r.put('holes', lambda: judge_holes(f, label, base_a()))
    return r


# --- Round c. ---

def chunk_t(size):
    return size // CHUNK // 2


def judge_waiting(f, label):
    w = f.table(f'{label}-waiting-wait.tsv')
    st = f.status(f'{label}-after-write.txt')
    what = f'{label}-after-write.txt'
    word = key(st, 'cache_hydrate', what)
    fetched, filled = nkey(st, 'cache_hydrate_fetched', what), nkey(st, 'cache_hydrate_filled', what)
    if number(w.get('seconds')) is None:
        raise Missing(f'with object storage stopped the status never said cache_hydrate waiting in '
                      f'{w.get("limit", "?")} s: the walk\'s fetch was not shown under way')
    if word != 'waiting' or fetched == 0 or filled != 0:
        raise Missing(f'after the write cache_hydrate {word}, cache_hydrate_fetched {fetched}, cache_hydrate_filled '
                      f'{filled}: the write did not land while the walk\'s fetch was under way')
    return 'ok', (f'waiting {w["seconds"]} s after the start; after the write still waiting, {fetched} blocks asked, '
                  'none filled')


def blocks_of(b):
    return [b[i * BLOCK:(i + 1) * BLOCK] for i in range(len(b) // BLOCK)]


def chunk_said(f, fn, written, base_chunk):
    """FN (chunk T) -> (write kept?, other blocks the base's?, detail)."""
    if (f.text(fn.replace('.bin', '.rc')) or '').strip() != '0':
        raise Missing(f'{fn}\'s read ended {(f.text(fn.replace(".bin", ".rc")) or "missing").strip()}')
    got = f.raw(fn)
    if len(got) != CHUNK:
        raise Missing(f'{fn} holds {len(got)} bytes, not {CHUNK}')
    g, b = blocks_of(got), blocks_of(base_chunk)
    kept = g[T_BLOCK] == written
    others = [j for j in range(BLOCKS) if j != T_BLOCK and g[j] != b[j]]
    how = 'the written bytes' if kept else ('the base\'s bytes: the fill went over the write'
                                            if g[T_BLOCK] == b[T_BLOCK] else 'neither the write\'s nor the base\'s')
    return kept, others, how


def round_c_inputs(f, fs):
    written = f.raw(f'{fs}-c-written.bin')
    if len(written) != BLOCK:
        raise Missing(f'{fs}-c-written.bin holds {len(written)} bytes')
    base_chunk = f.raw(f'{fs}-base-chunk.bin')
    if len(base_chunk) != CHUNK:
        raise Missing(f'{fs}-base-chunk.bin holds {len(base_chunk)} bytes')
    return written, base_chunk


def judge_write_wins(f, label, fs):
    rc = (f.text(f'{label}-write.rc') or '').strip()
    if rc == '':
        raise Missing(f'no {label}-write.rc')
    if rc != '0':
        err = cc.flat(f.text(f'{label}-write.err') or '')[:160]
        return 'FAILED', f'the write into the block under fetch ended {rc}: {err}'
    if f.table(f'{label}-wait.tsv').get('word') != 'promoted':
        return 'INFO', 'not judged: the walk was not promoted'
    written, base_chunk = round_c_inputs(f, fs)
    kept, _, how = chunk_said(f, f'{label}-chunk.bin', written, base_chunk)
    if not kept:
        return 'FAILED', f'block {T_BLOCK} of chunk {chunk_t_of(f)} holds {how}: the write did not win over the fetch'
    return 'ok', f'block {T_BLOCK} of chunk {chunk_t_of(f)} holds the written bytes after the promotion'


def chunk_t_of(f):
    return chunk_t(int(f.need('size.txt').strip()))


def judge_c_blocks(f, label, fs, base, size):
    written, base_chunk = round_c_inputs(f, fs)
    _, others, _ = chunk_said(f, f'{label}-chunk.bin', written, base_chunk)
    t = chunk_t(size)
    v, d = held_to_base(f, f'{label}-read', base, size, 'after the promotion, every chunk but T', skip=(t,))
    if others:
        return 'FAILED', f'blocks {" ".join(map(str, others[:12]))} of chunk {t} differ from the base; {d}'
    return v, f'chunk {t}\'s other blocks as the base; {d}'


def judge_c_restart(f, label, fs, base, size):
    st = f.status(f'{label}-restart.txt')
    cv = key(st, 'cache_volume', f'{label}-restart.txt')
    written, base_chunk = round_c_inputs(f, fs)
    kept, others, how = chunk_said(f, f'{label}-restart-chunk.bin', written, base_chunk)
    t = chunk_t(size)
    v, d = held_to_base(f, f'{label}-restart-read', base, size, 'every chunk but T', skip=(t,))
    wrong = []
    if cv != '0':
        wrong.append(f'cache_volume {cv}')
    if not kept:
        wrong.append(f'block {T_BLOCK} of chunk {t} holds {how}')
    if others:
        wrong.append(f'blocks {" ".join(map(str, others[:12]))} of chunk {t} differ from the base')
    if v != 'ok':
        wrong.append(d)
    if wrong:
        return 'FAILED', f'the restart: {"; ".join(wrong)}'
    return 'ok', f'the restart serves it complete, the written block and the base as after the promotion; {d}'


def round_c(f, fs, base, size, plant):
    label = f'{fs}-c'
    r = Round(label)
    t = chunk_t(size)
    r.put('planted', lambda: judge_planted(f, [f'{label}-s2.log', f'{label}-s1.log', f'{label}-s3.log'], plant))
    r.put('vbase', lambda: judge_vbase(f, label, fs))

    def rest():
        n = size // CHUNK
        p = judge_rest(f, label, [i for i in range(n) if i != t])
        want = size // BLOCK - BLOCKS
        if p != want:
            raise Missing(f'serve 1 at rest with {p} blocks present, not {want} (every block but chunk {t}\'s): the '
                          'walk would not find chunk T alone absent')
        return 'ok', f'every block but chunk {t}\'s present at rest ({p})'
    r.put('rest', rest)
    r.put('waiting', lambda: judge_waiting(f, label))
    r.put('promoted', lambda: judge_promoted(f, label, False))
    r.put('write_wins', lambda: judge_write_wins(f, label, fs))
    r.put('blocks', lambda: judge_c_blocks(f, label, fs, base, size))
    r.put('restart', lambda: judge_c_restart(f, label, fs, base, size))
    return r


# --- The kill rounds. ---

def judge_reached(f, label, point):
    k = f.table(f'{label}-kill.tsv')
    line = HOOK_LINE + point + ':'
    said = f.log_has(f'{label}-armed.log', line)
    if k.get('status') != str(KILLED) or not said:
        raise Missing(f'the armed serve ended {k.get("status", "?")} ({k.get("how", "?")}), '
                      f'{"with" if said else "without"} the line `{line}`: the point was not reached')
    return 'ok', f'killed by its hook at {point} ({k.get("how")})'


def judge_killed(f, label):
    v = vread(f, f'{label}-vfile-killed.txt')
    return 'INFO', f'the kill left {v["magic"]} ({v["policy"]}), files {" ".join(sorted(v["files"]))}'


def restart_ready(f, label):
    return f.table(f'{label}-restart.tsv').get('outcome') == 'ready'


def judge_k_restart(f, label):
    t = f.table(f'{label}-restart.tsv')
    if t.get('outcome') == 'ready':
        return 'ok', 'the restart in the same boot serves the volume'
    log = cc.flat(' '.join((f.text(f'{label}-restart.log') or '').splitlines()[-2:]))[:200]
    return 'FAILED', f'the restart in the same boot was refused (status {t.get("status", "?")}): {log}'


def judge_state(f, label, point, size):
    if not restart_ready(f, label):
        return 'INFO', 'not judged: the restart was refused'
    st = f.status(f'{label}-restart-status.txt')
    what = f'{label}-restart-status.txt'
    cv = key(st, 'cache_volume', what)
    v = vread(f, f'{label}-vfile-restart.txt')
    wrong = []
    if point == 'new':
        p = nkey(st, 'cache_present_blocks', what)
        if v['policy'] != 'cache' or v['magic'] == 'SKYZVOL1':
            wrong.append(f'the volume file is {v["magic"]} ({v["policy"]}), not cache')
        if PRESENT not in v['files']:
            wrong.append(f'no {PRESENT}')
        if cv != '1':
            wrong.append(f'cache_volume {cv}')
        if p != size // BLOCK:
            wrong.append(f'{p} of {size // BLOCK} blocks present')
        good = 'still cache, every block present'
    else:
        why = complete_file(v)
        if why:
            wrong.append(why)
        if cv != '0':
            wrong.append(f'cache_volume {cv}')
        if point in ('rename', 'sync') and not f.log_has(f'{label}-restart.log', STALE_LINE):
            wrong.append(f'the restart did not say `{STALE_LINE}`')
        good = 'complete, no present.map' + (', the stale map\'s line said' if point in ('rename', 'sync') else '')
    if wrong:
        return 'FAILED', f'after the kill at {point}: {"; ".join(wrong)}'
    return 'ok', good


def judge_k_blocks(f, label, base, size):
    if not restart_ready(f, label):
        return 'INFO', 'not judged: the restart was refused'
    return held_to_base(f, f'{label}-read', base, size, 'in the restart')


def judge_promote(f, label):
    if not restart_ready(f, label):
        return 'INFO', 'not judged: the restart was refused'
    w = f.table(f'{label}-promote-wait.tsv')
    st = f.status(f'{label}-promote-status.txt')
    fetched = nkey(st, 'cache_hydrate_fetched', f'{label}-promote-status.txt')
    why = complete_file(vread(f, f'{label}-vfile-promote.txt'))
    wrong = []
    if w.get('word') != 'promoted' or number(w.get('seconds')) is None:
        wrong.append(f'not promoted in {w.get("limit", "?")} s (cache_hydrate {st.get("cache_hydrate", "missing")})')
    if fetched:
        wrong.append(f'{fetched} blocks fetched')
    if why:
        wrong.append(why)
    if VOLUME_NEW in vread(f, f'{label}-vfile-promote.txt')['files']:
        wrong.append(f'{VOLUME_NEW} is there')
    if wrong:
        return 'FAILED', f'serve --hydrate after the kill at new: {"; ".join(wrong)}'
    return 'ok', f'serve --hydrate promoted it {w["seconds"]} s on with no fetch'


def round_k(f, fs, point, base, size, plant):
    label = f'{fs}-{point}'
    r = Round(label)
    logs = [f'{label}-armed.log', f'{label}-restart.log', f'{label}-promote-s.log']
    r.put('planted', lambda: judge_planted(f, logs, plant))
    r.put('reached', lambda: judge_reached(f, label, point))
    reached = r.verdict('reached') == 'ok'
    r.put('killed', lambda: judge_killed(f, label))
    r.put('restart', lambda: judge_k_restart(f, label) if reached
          else ('INFO', 'not judged: the point was not reached'))
    r.put('state', lambda: judge_state(f, label, point, size) if reached
          else ('INFO', 'not judged: the point was not reached'))
    r.put('blocks', lambda: judge_k_blocks(f, label, base, size))
    if point == 'new':
        r.put('promote', lambda: judge_promote(f, label) if reached
              else ('INFO', 'not judged: the point was not reached'))
    return r


# --- The course. ---

def planned(kind, plants):
    """The rounds the course should begin: (fs, round, plant)."""
    if kind == 'plain':
        return [(fs, x, None) for fs in FSES for x in ('a', 'c')]
    if kind == 'kill':
        return [(fs, p, None) for fs in FSES for p in POINTS]
    return [('ext4', CONTROLS[p][1], p) for p in plants]


def own_rule(plant, f, r):
    """Why the pin's FAILED under PLANT is not the plant's own fault, or
    None where it is: a fill over a write that ended 0 (the block holds the
    base's bytes), a restart refused for no map where the kill left none."""
    label, fs = r.label, r.label.split('-')[0]
    if plant == 'hydrate-overwrites':
        rc = (f.text(f'{label}-write.rc') or 'missing').strip()
        if rc != '0':
            return f'the write ended {rc}: refused, not gone under the fill'
        _, base_chunk = round_c_inputs(f, fs)
        got = blocks_of(f.raw(f'{label}-chunk.bin'))
        if len(got) <= T_BLOCK or got[T_BLOCK] != blocks_of(base_chunk)[T_BLOCK]:
            return f'block {T_BLOCK} of chunk T does not hold the base\'s bytes: not the fill over the write'
    if plant == 'promote-map-first':
        if f.table(f'{label}-restart.tsv').get('outcome') == 'ready':
            return 'the restart was served'
        if not f.log_has(f'{label}-restart.log', MAP_REFUSAL):
            return f'the restart was refused, but not with `{MAP_REFUSAL}`'
        if PRESENT in vread(f, f'{label}-vfile-killed.txt')['files']:
            return f'the kill at new left {PRESENT}: the map was not removed first'
    return None


def judge_control(plant, r, f):
    key_, _, pin, premise = CONTROLS[plant]
    bad = [p for p in premise if r.verdict(p) != 'ok']
    if bad:
        return key_, 'ERROR', (f'{" ".join(f"{r.prefix}_{p}" for p in bad)} not ok under the plant: the control '
                               'shows nothing either way')
    v = r.verdict(pin)
    if v == 'FAILED':
        try:
            why = own_rule(plant, f, r)
        except (Missing, RigError) as e:
            why = str(e)
        if why:
            return key_, 'ERROR', (f'{r.prefix}_{pin} failed under the plant, but not by the plant\'s rule: {why}: '
                                   'the control shows nothing either way')
        return key_, 'CAUGHT', f'--plant {plant} caught by {r.prefix}_{pin}'
    if v in ('ERROR', 'WAITING', None):
        return key_, 'ERROR', f'{r.prefix}_{pin} read {v} under the plant: the control shows nothing either way'
    return key_, 'FAILED', f'--plant {plant} not caught by {r.prefix}_{pin}, which reads {v}'


def judge(name, rdir, size, rep):
    kind = COURSES[name]
    f = Facts(rdir)
    if not os.path.isdir(f.cdir):
        raise RigError('no DIR/h: the course left nothing')
    k = (f.text('kind.txt') or '').strip()
    if k != kind:
        raise RigError(f'kind.txt says {k!r}, not {kind}')
    hooks = (f.text('hooks.txt') or '').strip()
    if hooks.startswith('missing '):
        rep.put('hooks', 'WAITING', f'this skyzfsd\'s help offers no {hooks[8:]}: the course waits for it')
        return
    if hooks != 'ok':
        raise RigError(f'hooks.txt says {hooks!r}')
    plants = []
    if kind == 'planted':
        for ln in (f.text('plant.txt') or '').splitlines():
            how, _, p = ln.partition(' ')
            if p not in CONTROLS or how not in ('offered', 'missing'):
                raise RigError(f'plant.txt: {ln!r}')
            if how == 'missing':
                rep.put(CONTROLS[p][0], 'WAITING', f'this skyzfsd\'s help offers no --plant {p}: the control waits')
            else:
                plants.append(p)
        if not plants and not (f.text('plant.txt') or '').strip():
            raise RigError('no plant.txt')
    begun = {ln.split('\t')[0] for ln in (f.text('rounds.tsv') or '').splitlines() if ln}
    bases = {}
    for fs, x, plant in planned(kind, plants):
        label = f'{fs}-{x}'
        if fs not in bases:
            line, bases[fs] = base_line(f, fs, size)
            rep.put(*line)
        if label not in begun:
            rep.put(f'{label.replace("-", "_")}_round', 'ERROR', 'the round was not begun')
            continue
        base = bases[fs]
        if base is None:
            rep.put(f'{label.replace("-", "_")}_round', 'ERROR', f'no base of phase {fs} to hold the round against')
            continue
        if x == 'a':
            r = round_a(f, fs, base, size, plant)
        elif x == 'c':
            r = round_c(f, fs, base, size, plant)
        else:
            r = round_k(f, fs, x, base, size, plant)
        if plant is None:
            for line in r.keyed():
                rep.put(*line)
            continue
        for key_, verdict, detail in r.keyed():
            if verdict == 'ERROR':
                rep.put(key_, verdict, f'(under --plant {plant}) {detail}')
            else:
                rep.put(key_, 'INFO', f'(under --plant {plant}) {verdict}: {cc.flat(detail)}')
        rep.put(*judge_control(plant, r, f))
    for p, what in cc.read_verdicts(f.text('verdicts.tsv') or ''):
        rep.put(f'course_{p}', 'FAILED', what)
    err = f.text('rig-error.txt')
    if err:
        rep.put('rig_error', 'ERROR', err.strip())


def main():
    if len(sys.argv) == 4 and sys.argv[1] == '--vfile':
        return vfile(sys.argv[2], sys.argv[3])
    if len(sys.argv) == 4 and sys.argv[1] == '--holes':
        return holes(sys.argv[2], sys.argv[3])
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a course of cache-hyd-record.sh: {name}')
        if not sys.argv[5].isdigit():
            raise RigError(f'DEV_BYTES is not a number: {sys.argv[5]!r}')
        judge(name, rdir, int(sys.argv[5]), rep)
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
