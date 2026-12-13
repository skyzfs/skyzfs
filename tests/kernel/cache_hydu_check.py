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
  for chunk. FAILED otherwise.
- R_U_cut: the nudge (the pool imported, a file written and synced, the
  pool exported) took a cut (`cuts` rose: ERROR where it did not, the
  case not reached); the uploader then drained to idle with no cut held,
  `uploaded` rose, and node B's head moved from the one before (the
  phase's head for u1, u1's for u2). FAILED otherwise.
- R_U_nodeb: node B's image of the new head, read whole, is the device
  read whole after the drain, chunk for chunk, in every chunk that holds
  no label (the export writes the labels after its last cut, which no
  cut holds: those chunks are said, not judged). FAILED where a chunk
  differs or the device's read stopped; ERROR where node B's image was
  not read whole.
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
                                     'restart', 'u2_cut', 'u2_nodeb')},
    'ext4_u_u1_changed': 'INFO',
    'ext4_u_u2_changed': 'INFO',
}


def judge_cut(f, label, u, before_head):
    what = f'{label}-{u}'
    b = f.status(f'{what}-before.txt')
    d = f.status(f'{what}-drain.txt')
    cb, ca = hc.nkey(b, 'cuts', f'{what}-before.txt'), hc.nkey(d, 'cuts', f'{what}-drain.txt')
    ub, ua = hc.nkey(b, 'uploaded', f'{what}-before.txt'), hc.nkey(d, 'uploaded', f'{what}-drain.txt')
    if ca <= cb:
        raise Missing(f'the nudge took no cut (cuts {cb} to {ca}): the case was not reached')
    head = cc.read_head(f.need(f'{what}-row.txt'))
    said = (f'cuts {cb} to {ca}, uploaded {ub} to {ua}, upload_state {d.get("upload_state", "missing")}, cuts_held '
            f'{d.get("cuts_held", "missing")} after {d.get("seconds", "?")} s, head {str(before_head)[:16]} to '
            f'{str(head)[:16]}')
    wrong = []
    if d.get('upload_state') != 'idle' or d.get('cuts_held') != '0':
        wrong.append('the uploader did not drain to idle with no cut held')
    if ua <= ub:
        wrong.append('no cut was uploaded')
    if head is None or head == before_head:
        wrong.append('node B\'s head did not move')
    if wrong:
        return 'FAILED', f'{"; ".join(wrong)}: {said}'
    return 'ok', said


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
    label_differ = [i for i in labels if nb.chunks[i][0] != dev.chunks[i][0]]
    note = (f'; the label chunks ({" ".join(map(str, labels))}): {len(label_differ)} differ, as the export\'s labels '
            'are in no cut')
    if differ:
        return 'FAILED', (f'{len(differ)} chunks of node B\'s head are not the volume\'s '
                          f'({" ".join(map(str, differ[:12]))}){note}')
    return 'ok', f'node B\'s head is the volume\'s in {len(nb.chunks) - len(labels)} chunks{note}'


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
