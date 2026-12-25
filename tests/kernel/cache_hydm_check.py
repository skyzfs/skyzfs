#!/usr/bin/env python3
"""The cache rig's course chydm (M3.7, hydration with object storage out
of reach mid-walk; docs/skyzfs-m3-notes.md, "M3.7: as built (PR 1 ...)",
"Object storage out of reach", and "What testing's rigs must build for
M3.7", "A MinIO-down course"; the module docs of
crates/skyzfs-local/src/inplace/hydrate.rs), and what the checks of chydl
(cache_hydl_check.py) and chydu (cache_hydu_check.py) share with it: the
course's head (kind.txt, hooks.txt), the phases' bases, the rounds
begun, a round's lines put plain or under a plant, the course's verdicts
and the rig's error.

Usage: cache_hydm_check.py NAME DIR LOG BASE DEV_BYTES

Called by cache_check.py (the cache rig's CUT_CHECK) for chydm. What the
course recorded is in DIR/h (cache-hydm-record.sh says each file). The
lines, each `KEY VERDICT DETAIL` in DIR/results.tsv. A file the course
should have left and did not is ERROR (the rig's), never a pass. A status
that lacks a key the pin reads is WAITING (a daemon from before status
version 27), never a pass. A pin whose case was not reached (the walk not
under way when storage stopped) is ERROR where it is a premise, and INFO,
`not judged`, where the verdict is another pin's.

The lines:
- hooks: WAITING where this skyzfsd's help offers no --hydrate
  (hooks.txt), and then no other line.
- F_base (ext4, xfs): node B's image of head was read whole; ERROR
  otherwise.
- R_round: ERROR for each round the course should have begun and did not.

A round (R = F_m, and ext4_mc under the plant):
- R_planted: no serve said a plant's line, or under the plant serve 2
  said its own. ERROR otherwise.
- R_vbase: the volume's base is the phase's head. ERROR otherwise.
- R_rest: serve 1 read the first P chunks whole, and its status at rest
  has at least their blocks present: the walk's first absent block (A0)
  is P x 256. ERROR otherwise.
- R_walking: when object storage was stopped the walk was under way:
  cache_hydrate running, cache_hydrated past A0 and below
  cache_hydrate_total. ERROR otherwise (the case was not reached).
- R_waits: the status said cache_hydrate waiting within WAITS_S after
  storage stopped (the seconds said; the daemon says it once a fetch is
  5 s old, and the bound leaves room for the 1 s resolution of the
  script's clock and its poll; the script waits up to HM_WAIT_S, so a
  later word is said with its seconds). FAILED otherwise.
- R_present: the first P chunks, read by O_DIRECT while storage was down
  and before any write, ended (not at the limit: a read that hangs there
  is FAILED, a daemon that does not serve what is local) and are head's,
  chunk for chunk. FAILED otherwise.
- R_writes: each 4 KiB write while storage was down was taken (status 0
  within 60 s). FAILED otherwise.
- R_asked: at waiting the walk had asked for blocks it had not filled
  (cache_hydrate_fetched above cache_hydrate_filled), at least one
  `asked` write fell in what it had asked for (A0 to A0 +
  cache_hydrate_fetched), and once the writes and the polls were done the
  status still said waiting with no more asked: the writes landed while
  the walk's fetches were under way. ERROR otherwise (the control's
  premise).
- R_outage: every poll while storage was down said waiting (or held),
  none promoted, stopped, idle or running; cache_hydrated stayed below
  cache_hydrate_total; and the blocks asked and not filled were at most
  the walk's eight fetches of 64 (the walk begins no more than its
  eight). FAILED otherwise.
- R_promoted: once storage was back, the walk went running again (a
  poll said running before the first that said promoted) and was
  promoted within the limit. FAILED otherwise.
- R_fetched: at the promotion every block is local (cache_hydrated =
  cache_hydrate_total = the volume's blocks); cache_filled is at most the
  blocks absent at serve 1's rest (none filled twice) and at least that
  less the writes into blocks that were absent (none lost);
  cache_hydrate_filled at most cache_hydrate_fetched. FAILED otherwise;
  INFO, `not judged`, where it was not promoted.
- R_file: the volume file is version 1 (`complete`), no present.map, no
  volume.new. FAILED otherwise.
- R_writes_kept: after the promotion each written block (a write that
  was taken) holds the written bytes. FAILED otherwise; the detail says
  where the base's bytes are back (a fill over the write). A written
  chunk is read alone by dd (R-chunk-N.bin, .rc, .err): a read that the
  device stopped (dd's "error reading" with rc 1) or that came back
  short is the daemon's answer, FAILED; one with no status, at the
  limit (124), that could not open the device, or that ended 1 with no
  read error said is no evidence, ERROR.
- R_blocks: the device read whole after the promotion is head's, chunk
  for chunk, but for the written chunks, whose other blocks are head's.
  FAILED otherwise; a written chunk's read is judged as in
  R_writes_kept.
- R_restart: the restart serves it complete (cache_volume 0, version 1,
  no present.map), the written blocks hold the written bytes and every
  other block is head's. FAILED otherwise.

The control (ext4_mc, under --plant hydrate-overwrites, where the help
offers it): the round's lines are INFO with their verdict under the
plant, and its line reads them: WAITING where the help offers no such
plant (plant.txt); ERROR where a premise of the round is not ok or the
pin is not ok or FAILED; CAUGHT where its pin is FAILED by the plant's
own fault; FAILED where it is not:
- ctl_overwrites (hydrate-overwrites): R_writes_kept FAILED with at
  least one `asked` write (a write into a block the walk had asked for)
  holding head's bytes: the fill went over it. A pin FAILED only by
  another loss (a `present` write lost, bytes that are neither) is not
  the plant's and reads FAILED, not caught.

- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.
- rig_error: the course's own error (rig-error.txt), ERROR.

EXPECTED is each line's verdict on a working daemon whose help offers
the plant (test_cache_hydm_check.py holds a working course to it).

Exit 1: a line FAILED. Exit 2: a line ERROR, none FAILED. Exit 0
otherwise.
"""
import os
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_hyd_check as hc  # noqa: E402
import cache_kevict_check as kc  # noqa: E402

RigError = cc.RigError
Missing = hc.Missing
Waiting = hc.Waiting
number = hc.number
CHUNK = hc.CHUNK
BLOCK = hc.BLOCK
BLOCKS = hc.BLOCKS

COURSES = {'chydm': 'outage'}
FSES = ('ext4', 'xfs')
# --- The daemon's words (M3.7, #271 and its PR 2). Fix them here and in
# cache-hydm-record.sh together. ---
PLANT = 'hydrate-overwrites'
FETCH_BLOCKS = 64
IN_FLIGHT = 8
# What the status says while storage is down, once it has said waiting.
OUTAGE_WORDS = ('waiting', 'held')
# The most seconds from storage stopped to the status saying waiting: the
# daemon says it once a fetch is 5 s old (HYDRATE_WAITS in hydrate.rs);
# the script's clock counts whole seconds and polls.
WAITS_S = 10
# The control: its line, its round, the pin that must catch it, and the
# round's pins that must be ok before a catch counts.
CONTROLS = {
    PLANT: ('ctl_overwrites', 'mc', 'writes_kept',
            ('planted', 'vbase', 'rest', 'walking', 'waits', 'writes', 'asked', 'promoted')),
}
ROUND_PINS = ('planted', 'vbase', 'rest', 'walking', 'waits', 'present', 'writes', 'asked', 'outage', 'promoted',
              'fetched', 'file', 'writes_kept', 'blocks', 'restart')
EXPECTED = {
    **{f'{fs}_base': 'ok' for fs in FSES},
    **{f'{fs}_m_{p}': 'ok' for fs in FSES for p in ROUND_PINS},
    **{f'ext4_mc_{p}': 'INFO' for p in ROUND_PINS},
    'ctl_overwrites': 'CAUGHT',
}


# --- Shared by chydm, chydl, chydu and chydh. ---

def course_head(f, kind, rep):
    """kind.txt and hooks.txt: whether the course's rounds are judged."""
    if not os.path.isdir(f.cdir):
        raise RigError('no DIR/h: the course left nothing')
    k = (f.text('kind.txt') or '').strip()
    if k != kind:
        raise RigError(f'kind.txt says {k!r}, not {kind}')
    hooks = (f.text('hooks.txt') or '').strip()
    if hooks.startswith('missing '):
        rep.put('hooks', 'WAITING', f'this skyzfsd\'s help offers no {hooks[8:]}: the course waits for it')
        return False
    if hooks != 'ok':
        raise RigError(f'hooks.txt says {hooks!r}')
    return True


def begun(f):
    return {ln.split('\t')[0] for ln in (f.text('rounds.tsv') or '').splitlines() if ln}


def phase_base(f, fs, size, rep, bases):
    """F_base, once per phase; the base's read or None."""
    if fs not in bases:
        line, bases[fs] = hc.base_line(f, fs, size)
        rep.put(*line)
    return bases[fs]


def round_ready(f, label, base, rep):
    """Whether LABEL's round can be judged; its ERROR line where not."""
    key = f'{label.replace("-", "_")}_round'
    if label not in begun(f):
        rep.put(key, 'ERROR', 'the round was not begun')
        return False
    if base is None:
        rep.put(key, 'ERROR', 'no base of its phase to hold the round against')
        return False
    return True


def put_round(rep, r, plant=None):
    """R's lines, or under PLANT each INFO with its verdict (ERROR kept)."""
    for key_, verdict, detail in r.keyed():
        if plant is None:
            rep.put(key_, verdict, detail)
        elif verdict == 'ERROR':
            rep.put(key_, verdict, f'(under --plant {plant}) {detail}')
        else:
            rep.put(key_, 'INFO', f'(under --plant {plant}) {verdict}: {cc.flat(detail)}')


def finish(f, rep):
    for p, what in cc.read_verdicts(f.text('verdicts.tsv') or ''):
        rep.put(f'course_{p}', 'FAILED', what)
    err = f.text('rig-error.txt')
    if err:
        rep.put('rig_error', 'ERROR', err.strip())


def main_of(courses, judge, usage, argv=None):
    """The check's main: NAME DIR LOG BASE DEV_BYTES -> DIR/results.tsv."""
    argv = sys.argv if argv is None else argv
    if len(argv) not in (6, 7):
        sys.exit(usage)
    name, rdir = argv[1], os.path.abspath(argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in courses:
            raise RigError(f'not a course of this check: {name}')
        if not argv[5].isdigit():
            raise RigError(f'DEV_BYTES is not a number: {argv[5]!r}')
        judge(name, rdir, int(argv[5]), rep)
    except RigError as e:
        rep.put('rig_error', 'ERROR', str(e))
    except Exception as e:  # noqa: BLE001 -- anything else is the rig's too, not a verdict
        rep.put('rig_error', 'ERROR', f'{type(e).__name__}: {e}')
    rep.put('time', 'INFO', f'{time.monotonic() - t0:.0f} s')
    with open(os.path.join(rdir, 'results.tsv'), 'a') as fh:
        fh.write(''.join(ln + '\n' for ln in rep.lines))
    return rep.rc


def rc_of(f, fn):
    t = f.text(fn)
    if t is None:
        raise Missing(f'no {fn}')
    return t.strip()


# --- The writes and the chunks they fell in. ---

def writes(f, label):
    """LABEL-writes.tsv -> [(block, kind, rc)]."""
    out = []
    for ln in f.need(f'{label}-writes.tsv').splitlines():
        p = ln.split('\t')
        if len(p) != 3 or not p[0].isdigit() or p[1] not in ('present', 'ahead', 'asked'):
            raise RigError(f'{label}-writes.tsv: {ln!r}')
        out.append((int(p[0]), p[1], p[2]))
    if not out:
        raise Missing(f'{label}-writes.tsv names no write')
    return out


def written(f, label, block):
    b = f.raw(f'{label}-w{block}.bin')
    if len(b) != BLOCK:
        raise Missing(f'{label}-w{block}.bin holds {len(b)} bytes')
    return b


def chunk_of(f, fn, rc=True):
    """FN, a chunk read by dd: its bytes; Missing where the read (with RC,
    the device's, whose status is beside it) did not end 0."""
    if rc:
        said = (f.text(fn.replace('.bin', '.rc')) or 'missing').strip()
        if said != '0':
            raise Missing(f'{fn}\'s read ended {said}')
    b = f.raw(fn)
    if len(b) != CHUNK:
        raise Missing(f'{fn} holds {len(b)} bytes, not {CHUNK}')
    return b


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


def taken(ws):
    return [(b, k) for b, k, rc in ws if rc == '0']


HEADS = 'head\'s bytes: the fill went over the write'
NEITHER = 'neither'


def kept_in(f, label, fs, prefix):
    """The taken writes against the chunks PREFIX-C.bin, each read alone
    by dd from the device (device_chunk) -> (lost: [(block, kind, HEADS or
    NEITHER)], other blocks not the base's: [(chunk, block)], unread:
    [(chunk, what the device answered, [(block, kind)] written in it)],
    the writes taken).

    A chunk whose read stopped on the device's answer (dd's "error
    reading" with rc 1, or fewer bytes than a chunk) is the daemon's
    answer and goes in unread, for a verdict. A read that is no evidence
    (no .rc, the limit's 124, "failed to open", rc 1 with no read error
    said) raises Missing: ERROR."""
    ws = taken(writes(f, label))
    by_chunk = {}
    for b, k in ws:
        by_chunk.setdefault(b // BLOCKS, []).append((b, k))
    lost, others, unread = [], [], []
    for c, items in sorted(by_chunk.items()):
        dev, why = device_chunk(f, f'{label}-{prefix}-{c}.bin')
        if dev is None:
            unread.append((c, why, items))
            continue
        got = hc.blocks_of(dev)
        base = hc.blocks_of(chunk_of(f, f'{fs}-base-chunk-{c}.bin', rc=False))
        mine = {b % BLOCKS for b, _ in items}
        for b, k in items:
            j = b % BLOCKS
            if got[j] != written(f, label, b):
                lost.append((b, k, HEADS if got[j] == base[j] else NEITHER))
        others += [(c, j) for j in range(BLOCKS) if j not in mine and got[j] != base[j]]
    return lost, others, unread, len(ws)


def unread_said(unread):
    return '; '.join(f'chunk {c} ({len(items)} writes in it): {why}' for c, why, items in unread[:8])


def written_chunks(f, label):
    return sorted({b // BLOCKS for b, _, _ in writes(f, label)})


# --- The round. ---

def judge_rest(f, label, size):
    """-> (P chunks read, blocks present at rest)."""
    rec = f.read(f'{label}-part')
    rc = rc_of(f, f'{label}-part.rc')
    n = len(rec.chunks)
    if rc != '0' or rec.status != 'ok' or n == 0 or sorted(rec.chunks) != list(range(n)):
        raise Missing(f'serve 1\'s read ended {rc}: {n} chunks, {rec.status}: the blocks local at the walk\'s start '
                      'are not known')
    st = f.status(f'{label}-rest.txt')
    p = number(st.get('cache_present_blocks'))
    if p is None:
        raise Missing(f'{label}-rest.txt: cache_present_blocks {st.get("cache_present_blocks")!r}')
    if p < n * BLOCKS or p >= size // BLOCK:
        raise Missing(f'serve 1 at rest with {p} blocks present, not at least the {n * BLOCKS} of its {n} chunks and '
                      'below the volume\'s: the walk\'s first absent block is not known')
    return n, p


def judge_walking(f, label, a0):
    w = f.table(f'{label}-lead-wait.tsv')
    st = f.status(f'{label}-lead-status.txt')
    what = f'{label}-lead-status.txt'
    word = hc.key(st, 'cache_hydrate', what)
    hyd, total = hc.nkey(st, 'cache_hydrated', what), hc.nkey(st, 'cache_hydrate_total', what)
    if number(w.get('seconds')) is None or word != 'running' or not a0 < hyd < total:
        raise Missing(f'when storage was stopped cache_hydrate {word}, cache_hydrated {hyd} of {total} (the walk\'s '
                      f'first absent block {a0}), after {w.get("seconds")} s of {w.get("limit")}: the walk was not '
                      'under way, the case was not reached')
    return 'ok', f'the walk under way: {hyd} of {total} blocks local when storage was stopped'


def judge_waits(f, label):
    w = f.table(f'{label}-waiting-wait.tsv')
    st = f.status(f'{label}-waiting-status.txt')
    word = hc.key(st, 'cache_hydrate', f'{label}-waiting-status.txt')
    s = number(w.get('seconds'))
    if s is None:
        return 'FAILED', (f'storage stopped mid-walk and the status did not say waiting in {w.get("limit", "?")} s '
                          f'(cache_hydrate {word})')
    if s > WAITS_S:
        return 'FAILED', (f'cache_hydrate waiting only {w["seconds"]} s after storage stopped, past {WAITS_S} s '
                          '(the daemon says it once a fetch is 5 s old)')
    return 'ok', f'cache_hydrate waiting {w["seconds"]} s after storage stopped (at most {WAITS_S} s)'


def judge_present(f, label, base, n):
    rc = rc_of(f, f'{label}-present.rc')
    if rc == '124':
        return 'FAILED', 'the read of the local chunks did not end in its limit while storage was down'
    rec = kc.Read(f.need(f'{label}-present.tsv'), f'{label}-present.tsv')
    if rc != '0' or rec.status != 'ok' or sorted(rec.chunks) != list(range(n)):
        return 'FAILED', f'the read of the local chunks ended {rc}: {len(rec.chunks)} of {n} chunks, {rec.status}'
    differ = [i for i in range(n) if rec.chunks[i][0] != base.chunks[i][0]]
    if differ:
        return 'FAILED', (f'{len(differ)} of the {n} local chunks read while storage was down are not head\'s '
                          f'({" ".join(map(str, differ[:12]))})')
    return 'ok', f'the {n} local chunks read while storage was down, each head\'s'


def judge_writes(f, label):
    ws = writes(f, label)
    bad = [f'{b} ({k}) ended {rc}' + (' (not answered in 60 s)' if rc == '124' else '') for b, k, rc in ws if rc != '0']
    if bad:
        return 'FAILED', f'writes while storage was down not taken: {"; ".join(bad)}'
    kinds = ' '.join(f'{k} {sum(1 for _, x, _ in ws if x == k)}' for k in ('present', 'ahead', 'asked'))
    return 'ok', f'{len(ws)} writes taken while storage was down ({kinds})'


def judge_asked(f, label, a0):
    st = f.status(f'{label}-waiting-status.txt')
    what = f'{label}-waiting-status.txt'
    fetched, filled = hc.nkey(st, 'cache_hydrate_fetched', what), hc.nkey(st, 'cache_hydrate_filled', what)
    end = f.status(f'{label}-outage-end.txt')
    word_end = hc.key(end, 'cache_hydrate', f'{label}-outage-end.txt')
    fetched_end = hc.nkey(end, 'cache_hydrate_fetched', f'{label}-outage-end.txt')
    asked = [b for b, k, rc in writes(f, label) if k == 'asked' and rc == '0']
    inside = [b for b in asked if a0 <= b < a0 + fetched]
    wrong = []
    if st.get('cache_hydrate') != 'waiting':
        wrong.append(f'at the write cache_hydrate {st.get("cache_hydrate")}')
    if fetched <= filled:
        wrong.append(f'nothing under way (cache_hydrate_fetched {fetched}, cache_hydrate_filled {filled})')
    if not inside:
        wrong.append(f'no write taken among the blocks asked ({a0} to {a0 + fetched})')
    if word_end != 'waiting' or fetched_end != fetched:
        wrong.append(f'after the writes cache_hydrate {word_end}, cache_hydrate_fetched {fetched_end} (was {fetched})')
    if wrong:
        raise Missing(f'{"; ".join(wrong)}: the writes did not land while the walk\'s fetches were under way')
    return 'ok', (f'{fetched - filled} blocks asked and not filled; {len(inside)} writes among the blocks asked '
                  f'({" ".join(map(str, inside))})')


def judge_outage(f, label):
    rows = f.polls(f'{label}-outage')
    words = hc.words_of(rows, f'{label}-outage-polls.tsv')
    cap = IN_FLIGHT * FETCH_BLOCKS
    wrong, over = [], []
    for r in rows:
        fe, fi = number(r.get('cache_hydrate_fetched')), number(r.get('cache_hydrate_filled'))
        hy, tot = number(r.get('cache_hydrated')), number(r.get('cache_hydrate_total'))
        if fe is not None and fi is not None and fe - fi > cap:
            over.append(fe - fi)
        if hy is not None and tot is not None and hy >= tot:
            wrong.append(f'cache_hydrated {hy} of {tot}')
    odd = sorted({w for w in words if w not in OUTAGE_WORDS})
    if odd:
        wrong.append(f'cache_hydrate said {" ".join(odd)}')
    if over:
        wrong.append(f'{max(over)} blocks asked and not filled, past the walk\'s {IN_FLIGHT} fetches of {FETCH_BLOCKS}')
    if wrong:
        return 'FAILED', f'while storage was down: {"; ".join(dict.fromkeys(wrong))} ({len(rows)} polls)'
    return 'ok', f'{len(rows)} polls while storage was down, each {"/".join(dict.fromkeys(words))}, at most {cap} asked'


def judge_fetched(f, label, size, present):
    if f.table(f'{label}-wait.tsv').get('word') != 'promoted':
        return 'INFO', 'not judged: the walk was not promoted'
    st = f.status(f'{label}-status.txt')
    what = f'{label}-status.txt'
    total, hydrated = hc.nkey(st, 'cache_hydrate_total', what), hc.nkey(st, 'cache_hydrated', what)
    fetched, filled = hc.nkey(st, 'cache_hydrate_fetched', what), hc.nkey(st, 'cache_hydrate_filled', what)
    all_filled = hc.nkey(st, 'cache_filled', what)
    blocks = size // BLOCK
    absent = blocks - present
    into = sum(1 for _, k in taken(writes(f, label)) if k != 'present')
    said = (f'absent at serve 1\'s rest {absent}, writes into the absent part {into}, cache_filled {all_filled}, '
            f'cache_hydrate_fetched {fetched}, cache_hydrate_filled {filled}, cache_hydrated {hydrated} of {total}')
    wrong = []
    if total != blocks or hydrated != blocks:
        wrong.append(f'not every block of {blocks} is said local')
    if all_filled > absent:
        wrong.append('more blocks filled than were absent')
    if all_filled < absent - into:
        wrong.append('fewer blocks filled than were absent and not written')
    if filled > fetched:
        wrong.append('the walk filled more than it asked for')
    if wrong:
        return 'FAILED', f'{"; ".join(wrong)}: {said}'
    return 'ok', said


def judge_kept(f, label, fs, prefix, what):
    lost, _, unread, n = kept_in(f, label, fs, prefix)
    wrong = []
    if unread:
        wrong.append(f'{len(unread)} written chunks not read back: {unread_said(unread)}')
    if lost:
        said = '; '.join(f'{b} ({k}): {how}' for b, k, how in lost[:8])
        wrong.append(f'{len(lost)} of {n} written blocks lost: {said}')
    if wrong:
        return 'FAILED', f'{what}: {"; ".join(wrong)}'
    return 'ok', f'{what}: the {n} written blocks hold the written bytes'


def judge_dev(f, label, fs, base, size, read, prefix, what):
    """READ (whole) head's but for the written chunks, whose other blocks
    (PREFIX-C.bin) are head's -> (verdict, detail).

    The written chunks are read first: a chunk the device refused, or one
    whose other blocks are not head's, is the daemon's answer and FAILED
    even where READ is no evidence (Missing), as device_chunk splits a
    chunk's read; READ's Missing is ERROR only where the chunks show
    nothing wrong. A written chunk's read that is no evidence (kept_in's
    Missing) is ERROR only where READ shows nothing wrong: READ's FAILED
    stays FAILED, with the chunk's said beside it."""
    skip = written_chunks(f, label)
    try:
        _, others, unread, _ = kept_in(f, label, fs, prefix)
        no_chunks = None
    except Missing as e:
        others, unread, no_chunks = [], [], e
    try:
        v, d = hc.held_to_base(f, read, base, size, what, skip=skip)
    except Missing as e:
        if no_chunks is not None or (not unread and not others):
            raise
        v, d = 'ERROR', f'{what}: the whole read is no evidence ({e})'
    if no_chunks is not None:
        if v != 'FAILED':
            raise no_chunks
        return 'FAILED', f'{d}; the written chunks are no evidence ({no_chunks})'
    wrong = []
    if unread:
        wrong.append(f'{len(unread)} written chunks not read back: {unread_said(unread)}')
    if others:
        wrong.append(f'{len(others)} blocks of the written chunks are not head\'s '
                     f'({" ".join(f"{c}:{j}" for c, j in others[:12])})')
    if wrong:
        return 'FAILED', f'{"; ".join(wrong)}; {d}'
    return v, f'{d}; the written chunks\' other blocks head\'s'


def judge_restart(f, label, fs, base, size):
    st = f.status(f'{label}-restart.txt')
    cv = hc.key(st, 'cache_volume', f'{label}-restart.txt')
    wrong = [w for w in (hc.complete_file(hc.vread(f, f'{label}-vfile-restart.txt')),
                         None if cv == '0' else f'cache_volume {cv}') if w]
    v, d = judge_kept(f, label, fs, 'restart-chunk', 'in the restart')
    if v != 'ok':
        wrong.append(d)
    v, d2 = judge_dev(f, label, fs, base, size, f'{label}-restart-read', 'restart-chunk', 'in the restart')
    if v != 'ok':
        wrong.append(d2)
    if wrong:
        return 'FAILED', f'the restart: {"; ".join(wrong)}'
    return 'ok', f'the restart serves it complete; {d}; {d2}'


def round_m(f, fs, label, base, size, plant):
    r = hc.Round(label)
    r.put('planted', lambda: hc.judge_planted(f, [f'{label}-s2.log', f'{label}-s1.log', f'{label}-s3.log'], plant))
    r.put('vbase', lambda: hc.judge_vbase(f, label, fs))
    rest = []

    def judge_rest_line():
        rest.append(judge_rest(f, label, size))
        n, p = rest[0]
        return 'ok', f'serve 1 read the first {n} chunks and rests with {p} blocks present'
    r.put('rest', judge_rest_line)

    def a0():
        if not rest:
            raise Missing('serve 1\'s read is not known (R_rest): the walk\'s first absent block is not known')
        return rest[0][0] * BLOCKS

    def walking():
        return judge_walking(f, label, a0())
    r.put('walking', walking)
    under_way = r.verdict('walking') == 'ok'
    r.put('waits', lambda: judge_waits(f, label) if under_way else ('INFO', 'not judged: the walk was not under way'))

    def present():
        if not rest:
            raise Missing('serve 1\'s read is not known (R_rest)')
        return judge_present(f, label, base, rest[0][0])
    r.put('present', present)
    r.put('writes', lambda: judge_writes(f, label))
    r.put('asked', lambda: judge_asked(f, label, a0()))
    r.put('outage', lambda: judge_outage(f, label) if r.verdict('waits') == 'ok'
          else ('INFO', 'not judged: the status never said waiting'))
    r.put('promoted', lambda: hc.judge_promoted(f, label, True))
    r.put('fetched', lambda: judge_fetched(f, label, size, rest[0][1]) if rest
          else ('INFO', 'not judged: the blocks absent at the start are not known'))
    r.put('file', lambda: hc.judge_file(f, label))
    r.put('writes_kept', lambda: judge_kept(f, label, fs, 'chunk', 'after the promotion'))
    r.put('blocks', lambda: judge_dev(f, label, fs, base, size, f'{label}-read', 'chunk', 'after the promotion'))
    r.put('restart', lambda: judge_restart(f, label, fs, base, size))
    return r


def overwritten(f, label, fs):
    """The `asked` writes that read head's bytes after the promotion: the
    fill went over them (hydrate-overwrites' own fault). Missing where
    none is found and an `asked` write is in a chunk not read back: what
    it holds is not known."""
    lost, _, unread, _ = kept_in(f, label, fs, 'chunk')
    mine = [b for b, k, how in lost if k == 'asked' and how == HEADS]
    blind = [c for c, _, items in unread if any(k == 'asked' for _, k in items)]
    if not mine and blind:
        raise Missing(f'chunks {" ".join(map(str, blind))}, which hold `asked` writes, were not read back')
    return mine


def judge_control(plant, r, own):
    """The control's line: OWN() -> the blocks its pin lost by the plant's
    own fault, read only where the pin is FAILED."""
    key_, _, pin, premise = CONTROLS[plant]
    bad = [p for p in premise if r.verdict(p) != 'ok']
    if bad:
        return key_, 'ERROR', (f'{" ".join(f"{r.prefix}_{p}" for p in bad)} not ok under the plant: the control '
                               'shows nothing either way')
    v = r.verdict(pin)
    if v in ('ERROR', 'WAITING', None):
        return key_, 'ERROR', f'{r.prefix}_{pin} read {v} under the plant: the control shows nothing either way'
    if v != 'FAILED':
        return key_, 'FAILED', f'--plant {plant} not caught by {r.prefix}_{pin}, which reads {v}'
    try:
        mine = own()
    except (Missing, Waiting) as e:
        return key_, 'ERROR', f'{r.prefix}_{pin} FAILED, but what it lost is not known: {e}'
    if not mine:
        return key_, 'FAILED', (f'--plant {plant} not caught by its own fault: {r.prefix}_{pin} FAILED, but no '
                                'write into a block the walk had asked for holds head\'s bytes')
    return key_, 'CAUGHT', (f'--plant {plant} caught by {r.prefix}_{pin}: {len(mine)} writes into blocks the walk '
                            f'had asked for hold head\'s bytes ({" ".join(map(str, mine[:8]))})')


def judge(name, rdir, size, rep):
    f = hc.Facts(rdir)
    if not course_head(f, COURSES[name], rep):
        return
    plant = (f.text('plant.txt') or '').strip()
    if plant not in (f'offered {PLANT}', f'missing {PLANT}'):
        raise RigError(f'plant.txt says {plant!r}')
    bases = {}
    for fs, label, p in (('ext4', 'ext4-m', None), ('ext4', 'ext4-mc', PLANT), ('xfs', 'xfs-m', None)):
        base = phase_base(f, fs, size, rep, bases)
        if p and plant == f'missing {p}':
            rep.put(CONTROLS[p][0], 'WAITING', f'this skyzfsd\'s help offers no --plant {p}: the control waits')
            continue
        if not round_ready(f, label, base, rep):
            continue
        r = round_m(f, fs, label, base, size, p)
        put_round(rep, r, p)
        if p:
            rep.put(*judge_control(p, r, lambda: overwritten(f, label, fs)))
    finish(f, rep)


def main(argv=None):
    return main_of(COURSES, judge, __doc__, argv)


if __name__ == '__main__':
    sys.exit(main())
