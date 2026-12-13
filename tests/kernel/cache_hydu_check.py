#!/usr/bin/env python3
"""The cache rig's course chydu (M3.7, an upload across the promotion;
docs/skyzfs-m3-notes.md, "M3.7: as built (PR 1 ...)", "The promotion",
and "What testing's rigs must build for M3.7": "An upload across the
promotion").

Usage: cache_hydu_check.py NAME DIR LOG BASE DEV_BYTES

Called by cache_check.py (the cache rig's CUT_CHECK) for chydu. What the
course recorded is in DIR/h (cache-hydu-record.sh says each file); the
course's head and the base's line are cache_hydm_check.py's. A file the
course should have left and did not is ERROR; a status key a pin reads
that is not there is WAITING.

The lines (R = ext4_u; U = u1, the upload in the serve that promoted,
and u2, the upload after the restart):
- hooks: WAITING where the help offers no --hydrate, and no other line.
- ext4_base: node B's image of head was read whole; ERROR otherwise.
- R_round: ERROR where the round was not begun.
- R_planted: no serve said a plant's line. ERROR otherwise.
- R_vbase: the volume's base is the phase's head. ERROR otherwise.
- R_promoted: cache_hydrate went running, then promoted within the
  limit. FAILED otherwise.
- R_file: after the promotion the volume file is version 1 (`complete`),
  no present.map, no volume.new. FAILED otherwise.
- R_blocks: the device read whole after the promotion is head's, chunk
  for chunk. FAILED otherwise, a read that stopped on the device's
  answer included; ERROR where the read is no evidence, as R_U_nodeb
  says.
- R_U_cut: the nudge (the pool imported, a file written and synced, the
  pool exported) took a cut (`cuts` rose), the uploader then drained to
  idle with no cut held, `uploaded` rose, and node B's head moved from
  the one before (the phase's head for u1, u1's for u2). FAILED
  otherwise: a promoted volume whose nudge takes no cut is the
  regression this course is for (the uploader after the map's removal).
- R_U_nodeb: node B's image of the new head, read whole, is the device
  read whole after the drain, chunk for chunk, in every chunk that holds
  no label; and in the label chunks (the first and the last, copied
  byte for byte from both) every byte outside the labels (the first and
  the last LABEL bytes of the device) is the device's. The labels
  themselves are said, not judged here: the export writes them after
  its last cut, which no cut holds; R_U_import judges what they lead to.
  FAILED where a chunk or a byte differs, where the device's label
  chunk, read twice after the drain (in the whole read and alone),
  reads two ways, and where a read of the device after the drain
  stopped on the device's answer: the volume is complete and drained,
  so an error (EIO), a short read or an end before the device's size is
  the daemon's wrong answer to a case that was built. ERROR where a read
  is no evidence: node B's image was not read whole; a read of the
  device recorded no end (no end line, no status, or a label chunk's
  `dd` that wrote no "error reading" line), could not open the device,
  or did not end in its limit (124, from lim); or a copy of node B's
  chunk is not the chunk read.
- R_U_import: node B's image of the new head, on a read-only loop
  device, imports read-only (`zpool import -o readonly=on -f`), and each
  nudge file written so far (nudge-R-u1, and for u2 nudge-R-u2 too)
  reads back with the digest it was written with (R-nudges.tsv): the
  labels and uberblocks node B holds lead to the pool the nudges wrote.
  FAILED where the import ended other than 0 (124: it did not end) or a
  file is unreadable or has another digest; ERROR where the course
  recorded no import.
- R_U_changed (INFO): the chunks of the new head that are not the
  phase's head's: what the pool wrote, uploaded.
- R_restart: the restart serves the volume complete (cache_volume 0,
  version 1, no present.map). FAILED otherwise.
- course_PIN, rig_error: as cache_hydm_check.py's.

EXPECTED is each line's verdict on a working daemon
(test_cache_hydu_check.py holds a working course to it). No plant of this
build changes what these pins read: the course has no control, and each
pin's fault is planted in its tests.

Exit 1: a line FAILED. Exit 2: a line ERROR, none FAILED. Exit 0
otherwise.
"""
import hashlib
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_hyd_check as hc  # noqa: E402
import cache_hydm_check as mc  # noqa: E402
import cache_kevict_check as kc  # noqa: E402

RigError = cc.RigError
Missing = hc.Missing
number = hc.number
CHUNK = hc.CHUNK

COURSES = {'chydu': 'upload'}
UPLOADS = ('u1', 'u2')
EXPECTED = {
    'ext4_base': 'ok',
    **{f'ext4_u_{p}': 'ok' for p in ('planted', 'vbase', 'promoted', 'file', 'blocks', 'u1_cut', 'u1_nodeb',
                                     'u1_import', 'restart', 'u2_cut', 'u2_nodeb', 'u2_import')},
    'ext4_u_u1_changed': 'INFO',
    'ext4_u_u2_changed': 'INFO',
}


def judge_cut(f, label, u, before_head):
    what = f'{label}-{u}'
    b = f.status(f'{what}-before.txt')
    d = f.status(f'{what}-drain.txt')
    cb, ca = hc.nkey(b, 'cuts', f'{what}-before.txt'), hc.nkey(d, 'cuts', f'{what}-drain.txt')
    ub, ua = hc.nkey(b, 'uploaded', f'{what}-before.txt'), hc.nkey(d, 'uploaded', f'{what}-drain.txt')
    head = cc.read_head(f.need(f'{what}-row.txt'))
    said = (f'cuts {cb} to {ca}, uploaded {ub} to {ua}, upload_state {d.get("upload_state", "missing")}, cuts_held '
            f'{d.get("cuts_held", "missing")} after {d.get("seconds", "?")} s, head {str(before_head)[:16]} to '
            f'{str(head)[:16]}')
    wrong = []
    if ca <= cb:
        wrong.append('the nudge took no cut')
    if d.get('upload_state') != 'idle' or d.get('cuts_held') != '0':
        wrong.append('the uploader did not drain to idle with no cut held')
    if ua <= ub:
        wrong.append('no cut was uploaded')
    if head is None or head == before_head:
        wrong.append('node B\'s head did not move')
    if wrong:
        return 'FAILED', f'{"; ".join(wrong)}: {said}'
    return 'ok', said


def label_ranges(i, size):
    """The byte ranges of chunk I, within it, that hold labels."""
    lo, hi = i * CHUNK, (i + 1) * CHUNK
    out = []
    for a, b in ((0, kc.LABEL), (size - kc.LABEL, size)):
        a, b = max(a, lo), min(b, hi)
        if a < b:
            out.append((a - lo, b - lo))
    return out


def outside(data, ranges):
    """DATA with the bytes in RANGES left out."""
    keep, at = [], 0
    for a, b in sorted(ranges):
        keep.append(data[at:a])
        at = b
    keep.append(data[at:])
    return b''.join(keep)


def device_chunk(f, fn):
    """FN, a chunk of the device read alone by `dd` under lim (FN's .rc and
    .err beside it) -> (its bytes, None), or (None, what the device
    answered) where the read stopped on the device's answer: dd's "error
    reading" (rc 1) or fewer bytes than a chunk. Missing where the read is
    no evidence: no status, the limit (124), the device not opened, or an
    end that dd did not explain."""
    stem = fn[:-len('.bin')] if fn.endswith('.bin') else fn
    rc = f.text(f'{stem}.rc')
    if rc is None:
        raise Missing(f'no {stem}.rc: the read\'s end was not recorded')
    rc = rc.strip()
    err = cc.flat(f.text(f'{stem}.err') or '')[:200]
    if rc == '124':
        raise Missing(f'{fn}\'s read did not end in its limit')
    if rc != '0':
        if rc == '1' and 'failed to open' not in err and 'error reading' in err:
            return None, f'the read ended 1: {err}'
        raise Missing(f'{fn}\'s read ended {rc!r} with no read error said: {err or "no message"}')
    b = f.raw(fn)
    if len(b) != CHUNK:
        return None, f'the read ended 0 with {len(b)} bytes of {CHUNK}'
    return b, None


def judge_nodeb(f, label, u, size):
    what = f'{label}-{u}'
    nb = f.read(f'{what}-nodeb')
    if not nb.whole(size):
        raise Missing(f'node B\'s image of head was not read whole: {nb.bytes} of {size} bytes, {nb.status}')
    dev, why = hc.whole(f, f'{what}-dev', size)
    if dev is None:
        return 'FAILED', f'the device after the drain: {why}'
    labels = [i for i in sorted(nb.chunks) if kc.holds_a_label(i, size)]
    differ = [i for i in sorted(nb.chunks) if i not in labels and nb.chunks[i][0] != dev.chunks[i][0]]
    wrong, notes = [], []
    for i in labels:
        nbc = mc.chunk_of(f, f'{what}-nodeb-chunk-{i}.bin', rc=False)
        if hashlib.sha256(nbc).hexdigest() != nb.chunks[i][0]:
            raise Missing(f'{what}-nodeb-chunk-{i}.bin is not chunk {i} of node B\'s image as read')
        dvc, why = device_chunk(f, f'{what}-dev-chunk-{i}.bin')
        if dvc is None:
            wrong.append(f'the device\'s label chunk {i} after the drain: {why}')
            continue
        if hashlib.sha256(dvc).hexdigest() != dev.chunks[i][0]:
            wrong.append(f'the device\'s label chunk {i} read twice after the drain, two ways')
            continue
        ranges = label_ranges(i, size)
        if outside(nbc, ranges) != outside(dvc, ranges):
            wrong.append(f'chunk {i} of node B\'s head differs from the volume\'s outside its labels')
            continue
        n = sum(1 for a, b in ranges for j in range(a, b, hc.BLOCK) if nbc[j:j + hc.BLOCK] != dvc[j:j + hc.BLOCK])
        notes.append(f'{i}: {n} label blocks differ')
    if differ:
        wrong.insert(0, f'{len(differ)} chunks of node B\'s head are not the volume\'s '
                        f'({" ".join(map(str, differ[:12]))})')
    if wrong:
        return 'FAILED', '; '.join(wrong)
    return 'ok', (f'node B\'s head is the volume\'s in {len(nb.chunks) - len(labels)} chunks, and in the label '
                  f'chunks outside the labels ({"; ".join(notes)}: the export\'s labels are in no cut)')


def judge_import(f, label, u):
    what = f'{label}-{u}'
    rc = mc.rc_of(f, f'{what}-import.rc')
    if rc != '0':
        how = 'did not end' if rc == '124' else f'ended {rc}'
        return 'FAILED', (f'the read-only import of node B\'s head {how}: '
                          f'{cc.flat(f.text(f"{what}-import.out") or "")[:200]}')
    nudges = []
    for ln in f.need(f'{label}-nudges.tsv').splitlines():
        p = ln.split('\t')
        if len(p) != 2 or not p[0].startswith('nudge-'):
            raise RigError(f'{label}-nudges.tsv: {ln[:120]!r}')
        nudges.append((p[0], p[1]))
    want = [x for x in nudges if x[0] in {f'nudge-{label}-{v}' for v in UPLOADS[:UPLOADS.index(u) + 1]}]
    if len(want) != UPLOADS.index(u) + 1:
        raise Missing(f'{label}-nudges.tsv names {len(want)} of the nudges up to {u}')
    rows = [ln.split('\t') for ln in f.need(f'{what}-digests.tsv').splitlines()]
    if [tuple(r[:2]) for r in rows] != want or any(len(r) != 3 for r in rows):
        raise RigError(f'{what}-digests.tsv: not each nudge so far with the digest it was written with')
    bad = [f'{r[0]} {"unreadable" if r[2] == "unreadable" else "another digest"}' for r in rows if r[2] != r[1]]
    if bad:
        return 'FAILED', f'node B\'s head imports read-only, but {"; ".join(bad)}'
    return 'ok', (f'node B\'s head imports read-only; {" ".join(r[0] for r in rows)} read back with the digest '
                  'written')


def judge_changed(f, label, u, base):
    nb = f.read(f'{label}-{u}-nodeb')
    changed = [i for i in sorted(nb.chunks) if base.chunks.get(i, (None,))[0] != nb.chunks[i][0]]
    return 'INFO', (f'{len(changed)} chunks of the new head not the phase\'s head\'s '
                    f'({" ".join(map(str, changed[:16]))})')


def round_u(f, base, size):
    label = 'ext4-u'
    r = hc.Round(label)
    r.put('planted', lambda: hc.judge_planted(f, [f'{label}-s1.log', f'{label}-s2.log'], None))
    r.put('vbase', lambda: hc.judge_vbase(f, label, 'ext4'))
    r.put('promoted', lambda: hc.judge_promoted(f, label, True))
    r.put('file', lambda: hc.judge_file(f, label))
    r.put('blocks', lambda: hc.held_to_base(f, f'{label}-read', base, size, 'after the promotion'))
    heads = {'u1': lambda: hc.head_of(f, 'ext4'), 'u2': lambda: cc.read_head(f.need(f'{label}-u1-row.txt'))}
    for u in UPLOADS:
        if u == 'u2':
            r.put('restart', lambda: hc.judge_restart_complete(f, f'{label}-restart.txt',
                                                               f'{label}-vfile-restart.txt'))
        r.put(f'{u}_cut', lambda u=u: judge_cut(f, label, u, heads[u]()))
        r.put(f'{u}_nodeb', lambda u=u: judge_nodeb(f, label, u, size))
        r.put(f'{u}_import', lambda u=u: judge_import(f, label, u))
        r.put(f'{u}_changed', lambda u=u: judge_changed(f, label, u, base))
    return r


def judge(name, rdir, size, rep):
    f = hc.Facts(rdir)
    if not mc.course_head(f, COURSES[name], rep):
        return
    base = mc.phase_base(f, 'ext4', size, rep, {})
    if mc.round_ready(f, 'ext4-u', base, rep):
        mc.put_round(rep, round_u(f, base, size))
    mc.finish(f, rep)


def main(argv=None):
    return mc.main_of(COURSES, judge, __doc__, argv)


if __name__ == '__main__':
    sys.exit(main())
