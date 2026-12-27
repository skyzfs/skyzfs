#!/usr/bin/env python3
"""The efficiency harness's judge (M4.T0b; docs/skyzfs-m4-t0-plan.md §3, §5 to §8).

    eff_check.py commit DIR HEX IMAGE [--verify]   one window commit's facts, while its copy is on disk
    eff_check.py judge DIR                          the pins, the controls, the ratios -> exit 0, 1 or 2
    eff_check.py listing PAGE.xml...                ListObjectsV2 pages -> KEY<TAB>SIZE lines
    eff_check.py window DIR                         c0, then the window's commits, one a line
    eff_check.py bound DIR                          at the catch-up bound: 0 when it is the only cause, else 2
    eff_check.py store DIR                          at a full store: 0 when it is the only cause, else 2
    eff_check.py attempts ROOT                      step 7's attempts, ROOT/RUN/eff-rig-IMAGE-autotrim-X/
                                                    (docs/skyzfs-m4-t0c-plan.md §5): each attempt's
                                                    outcome, each row's window-open rate and median

What the recording (eff-record.sh) leaves in DIR, all tab-separated:

- put-log.tsv: the counting proxy's lines (put_count.py) and its total.
- refs-key.txt: the refs object's key. refs-bodies/SEQ.bin (and
  SEQ.incomplete): the refs PUTs' bodies. refs-decoded/SEQ.tsv and
  SEQ.rc: `skyzfs-nodeb decode-refs` of each body and its exit code.
- commits.tsv: for every commit object PUT `ok`, the first line of
  `skyzfs-nodeb log --from HEX` (`commit HEX PARENT GROUP EPOCH`), or
  `unreadable HEX`: a commit's parent read from its own object.
- c0.txt: the window's c0, T, the tail: the child of B, the first commit
  on head's chain whose group is past G (docs/skyzfs-m4-t0c-plan.md §1).
  k.txt: K. log.tsv:
  `skyzfs-nodeb log` once the run was drained (head down).
- map/HEX.tsv and map/HEX.rc: `skyzfs-nodeb map --commit HEX`, for the
  window's commits, the tail (c0, read back too) and the backlog's
  commits.
- get/HEX.txt and get/HEX.rc, zdbc/HEX.txt, zdb/HEX.txt and zdb/HEX.rc:
  the copy read back by hash, `zdb -C` and `zdb -bbbbb` on it. The
  subcommand `commit` reads them with the image, before the image is
  deleted, and writes facts/HEX.json (the recording then compresses
  zdb/HEX.txt; the judge reads only the facts).
  On an encrypted volume (the status's `encryption 1`) a map also says
  `segment_bytes stored`: its segments' lengths are the sealed bytes, the
  frames' tags included, while its runs and map_data_bytes are plaintext.
  U is the bytes offered, so stored too, and L is plaintext: the ratios
  count the encryption's overhead against the 1.5. ratio_window_plain,
  INFO, is the same ratio with the tags and envelopes taken off. That line
  beside a plain volume's status, or an encrypted one's map without it, is
  the rig's error.
- listing.tsv: KEY SIZE of every object under the volume's prefix after
  the drain. status-open.txt, status-close.txt: `skyzfsd status`.
- catchup.txt: KEY VALUE lines: `state` (`opened`, or `bound_hit` when
  head's group did not pass G within `limit` seconds), `head_group`,
  `aged_group` (G), `seconds`, `limit`, and `put_lines` and
  `proxy_notes`, the lines of put-log.tsv and put-count.log at that
  moment. With `bound_hit` the judge reads only the PUT log, the refs
  key, the status at the bound (status-close.txt), put-count.log and
  info.tsv: NOT MEASURED and exit 0 when the bound is the only cause.
  `store_full`: the store filled before head's group passed G.
- store.txt: KEY VALUE lines, the store's room at the last check
  (docs/skyzfs-m4-t0c-plan.md §2): `state` (`room` or `full`), `phase`
  (`catchup`, `window` or `after_ck`), `cause` (`none`, `cap`, `floor`
  or `507`), `fs_free` and `reserve` (`skyzfsd status`'s cache_fs_free
  and cache_reserve), `floor`, `bucket` (the ok PUTs' offered bytes),
  `cap`, `limit`, `n507`, and `put_lines` and `proxy_notes` then. A
  full store before cK is NOT MEASURED (store full), read as the bound
  is, with the refs bodies decoded at the stop (a refs PUT refused 412 is
  told by them: refused_races); after cK only the seed is given up.
- backlog.txt: `aged_group G` (the pool's last group when the aging
  ended), then `backlog HEX` for each commit of the catch-up, oldest
  first: above head at the aging's end, up to the first whose group is
  past G (B). The tail T is B's child and the window's c0.
- lost-phase.txt: present when the ctl_lost phase ran. seed.txt: `seed HEX`,
  the first commit of a new cut state on the aged image, or `none REASON`.
- info.tsv: NAME VALUE [NOTE] lines the recording measured (param_*,
  aged_*, proxy_cost_*, seed_*), copied into the results as INFO.

Writes results.tsv (NAME VERDICT VALUE DETAIL), cuts.tsv and summary.md.
Exit 0: every pin PASS and every control CAUGHT, the ratios INFO; 1: a
pin FAIL or a control MISSED (a verdict); 2: the rig's own error.

`attempts` prints `attempt IMAGE AUTOTRIM RUN OUTCOME RATIO_WINDOW
TAIL_RATIO C1 LOST_CUT_BYTES` for each job and `row IMAGE AUTOTRIM
COUNTED OPENED RATE BASELINE N OBSERVED` for each row ('-' where a
figure does not apply). BASELINE is the median ratio_window of the
row's opened windows; a row outside this round's baseline (arm with
autotrim on, §4 item 4) has none, and OBSERVED gives its windows and
median instead. Exit 1 when an attempt is a verdict; 2 when a run lacks
a row's artifact (an attempt is never dropped), on an exit-0 summary it
cannot read, or on any other failure.
"""
import copy
import json
import os
import re
import statistics
import sys
import xml.etree.ElementTree as ET

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import replay_check  # noqa: E402

# Gate G6 (docs/skyzfs-m4-notes.md) sets this to 1.5; until then every ratio is INFO.
RATIO_LIMIT = None
LABEL_FRONT = 4 << 20                  # the two front labels and the boot block
LABEL_BACK = 512 << 10                 # the two back labels
CUT_ROW = 'skyzfs/cut'
PUBLISH_META = ('skyzfs/snap/', 'skyzfs/pin/')
KINDS = ('segment', 'node', 'commit', 'refs', 'other')
# An encrypted volume's stored bytes (crates/skyzfs-crypt, frames.rs and object.rs): a segment is sealed in frames
# of 64 KiB of plaintext, each with a tag of 16 bytes; the refs object and a snapshot's object carry a salt and a
# tag, 48 bytes; a ZFS manifest the frame of its format too, 56.
FRAME = 64 << 10
TAG = 16
SEALED_REFS, SEALED_SNAP, SEALED_MANIFEST = 48, 48, 56
EMPTY = {'refs': {}, 'pins': frozenset(), 'meta': {}, 'owner': None}


class RigError(Exception):
    """The rig's own error: exit 2, never a verdict."""


# ------------------------------------------------------------- reading
def read_lines(path):
    if not os.path.exists(path):
        return []
    with open(path) as f:
        return [ln.rstrip('\n') for ln in f if ln.strip() and not ln.startswith('#')]


def read_text(path, default=None):
    if not os.path.exists(path):
        return default
    with open(path) as f:
        return f.read()


PUT_COLS = ('seq', 'ns_begin', 'ns_end', 'method', 'key', 'offered', 'received', 'wire', 'status', 'outcome',
            'if_match', 'etag')


def read_put_log(path, limit=None):
    """put-log.tsv -> (requests sorted by seq, the total line or None). limit: read only the first lines
    (the log as it was at the catch-up bound; a line written after it may be half there). Each request's
    `line` is its place in the log: the proxy writes a line when a request ends and gives the seq when it
    begins, so the two orders differ (first_lines)."""
    reqs, total = [], None
    lines = read_lines(path)
    for n, ln in enumerate(lines if limit is None else lines[:limit], 1):
        w = ln.split('\t')
        if w[0] == 'total':
            if len(w) != 5:
                raise RigError(f'a total line the judge cannot read: {ln[:120]}')
            total = tuple(int(x) for x in w[1:])
            continue
        if len(w) != len(PUT_COLS):
            raise RigError(f'a proxy line the judge cannot read: {ln[:120]}')
        r = dict(zip(PUT_COLS, w))
        for k in ('seq', 'ns_begin', 'ns_end', 'offered', 'received', 'wire'):
            r[k] = int(r[k])
        r['line'] = n
        reqs.append(r)
    reqs.sort(key=lambda r: r['seq'])
    seqs = [r['seq'] for r in reqs]
    if len(set(seqs)) != len(seqs):
        raise RigError('two proxy lines with one seq')
    return reqs, total


def first_lines(puts, n):
    """The requests of the log's first N lines (a stop's put_lines), in seq order."""
    return [r for r in puts if r['line'] <= n]


def decoded_state(lines):
    """`decode-refs` lines -> the refs object's state."""
    st = {'refs': {}, 'pins': set(), 'meta': {}, 'owner': None}
    for ln in lines:
        w = ln.split('\t')
        if w[0] == 'ref' and len(w) == 4:
            st['refs'][w[1]] = (w[2], int(w[3]))
        elif w[0] == 'pin' and len(w) == 3:
            st['pins'].add((w[1], w[2]))
        elif w[0] == 'meta' and len(w) == 4:
            st['meta'][w[1]] = (int(w[2]), w[3])
        elif w[0] == 'owner':
            st['owner'] = None if w[1:] == ['none'] else tuple(w[1:])
        else:
            raise RigError(f'a decode-refs line the judge cannot read: {ln[:120]}')
    st['pins'] = frozenset(st['pins'])
    return st


def parse_log(lines):
    """`skyzfs-nodeb log` lines -> [(hex, parent or None, group, epoch)], head first."""
    out = []
    for ln in lines:
        w = ln.split('\t')
        if w[:2] == ['commit', 'none']:
            continue
        if w[0] != 'commit' or len(w) != 5:
            raise RigError(f'a log line the judge cannot read: {ln[:120]}')
        out.append((w[1], None if w[2] == 'none' else w[2], w[3], int(w[4])))
    return out


def plain_len(stored):
    """The plaintext bytes of a segment of STORED bytes on an encrypted volume (n = T - 16 x ceil(T / (F + 16)), as
    FrameSize::plain_len), or None where no plaintext gives it (a last frame of 16 bytes or fewer)."""
    if stored <= 0:
        return 0 if stored == 0 else None
    frames = -(-stored // (FRAME + TAG))
    if stored - (frames - 1) * (FRAME + TAG) <= TAG:
        return None
    return stored - TAG * frames


def crypto_bytes(key, prefix, stored):
    """The bytes encryption added within an object KEY of STORED bytes on an encrypted volume, as the daemon's meter
    counts them (put_bytes_crypto): what the plaintext-based figures take off."""
    rest = key[len(prefix):] if key.startswith(prefix) else ''
    if rest.startswith('seg/'):
        n = plain_len(stored)
        return stored - n if n is not None else min(stored, TAG * -(-stored // (FRAME + TAG)))
    for start, n in (('snap/', SEALED_SNAP), ('skyzfs/manifest/', SEALED_MANIFEST)):
        if rest.startswith(start):
            return min(stored, n)
    return min(stored, SEALED_REFS) if rest == 'refs' else 0


def parse_map(text):
    """`map` lines -> runs, parent, segments, counts; `stored`: whether it says `segment_bytes stored`, which node B
    prints for an encrypted volume alone (map_labelled holds it against the status)."""
    m = {'runs': [], 'parent': None, 'segments': [], 'seg_count': None, 'seg_bytes': None, 'map_data': None,
         'stored': False}
    for ln in text.splitlines():
        w = ln.split('\t')
        if w[0] == 'extent' and len(w) == 4 and w[3] in ('data', 'zero'):
            m['runs'].append((int(w[1]), int(w[2]), w[3]))
        elif w[0] == 'parent' and len(w) == 2:
            m['parent'] = None if w[1] == 'none' else w[1]
        elif w[0] == 'segment' and len(w) == 3:
            m['segments'].append((w[1], int(w[2])))
        elif w[0] == 'segments' and len(w) == 3:
            m['seg_count'], m['seg_bytes'] = int(w[1]), int(w[2])
        elif w[0] == 'map_data_bytes' and len(w) == 2:
            m['map_data'] = int(w[1])
        elif w == ['segment_bytes', 'stored'] and not m['stored']:
            m['stored'] = True
        elif ln.strip():
            raise RigError(f'a map line the judge cannot read: {ln[:120]}')
    if m['seg_count'] is None or m['map_data'] is None:
        raise RigError('a map without its segments or map_data_bytes line')
    if len(m['segments']) != m['seg_count'] or sum(s[1] for s in m['segments']) != m['seg_bytes']:
        raise RigError('a map whose segment lines do not sum to its segments line')
    return m


def map_labelled(h, m, encrypted):
    """The rig's error where commit H's map does not agree with the status on what its segment bytes are."""
    if m['stored'] and not encrypted:
        raise RigError(f'the map of {h[:16]} says segment_bytes stored, an encrypted volume\'s line, and the status '
                       'says the volume is plain')
    if encrypted and not m['stored']:
        raise RigError(f'the map of {h[:16]} lacks the line segment_bytes stored, and the status says the volume is '
                       'encrypted')


def seg_plain(m):
    """The plaintext bytes that map M's segments hold: its segments' bytes, less the tags where they are stored
    sealed; None where a stored length is no sealed segment's."""
    if not m.get('stored'):
        return m['seg_bytes']
    lens = [plain_len(n) for _, n in m['segments']]
    return None if None in lens else sum(lens)


def map_within(h, m):
    """-> (ok, detail): commit H's map holds no more data, by its runs and by its map_data_bytes, than the segments it
    introduced: their plaintext, where they are stored sealed; and the two are one number, as node B sums it."""
    runs = sum(ln for _, ln, k in m['runs'] if k == 'data')
    data = max(runs, m['map_data'])
    if data > m['seg_bytes']:
        return False, f'commit {h[:16]}: map data {data} > segments {m["seg_bytes"]}'
    plain = seg_plain(m)
    if plain is None:
        return False, f'commit {h[:16]}: a segment stored in a length that no sealed plaintext gives'
    if data > plain:
        return False, f"commit {h[:16]}: map data {data} > the plaintext {plain} of segments {m['seg_bytes']}, stored"
    if runs != m['map_data']:
        return False, f"commit {h[:16]}: map_data_bytes {m['map_data']}, its data runs {runs}"
    return True, ''


def parse_status(text):
    out = {}
    for ln in (text or '').splitlines():
        w = ln.split(None, 1)
        if len(w) == 2:
            out[w[0]] = w[1].strip()
    return out


def listing_from_xml(pages):
    """ListObjectsV2 answers -> [(key, size)]."""
    out = []
    for page in pages:
        root = ET.fromstring(page)
        ns = ''
        if root.tag.startswith('{'):
            ns = root.tag.split('}')[0] + '}'
        for c in root.iter(f'{ns}Contents'):
            out.append((c.find(f'{ns}Key').text, int(c.find(f'{ns}Size').text)))
    return out


# --------------------------------------------------------- the kinds
def kind_of(key, prefix, refs_key):
    if key == refs_key:
        return 'refs'
    rest = key[len(prefix):] if key.startswith(prefix) else None
    if rest is not None:
        for p, k in (('seg/', 'segment'), ('node/', 'node'), ('commit/', 'commit')):
            if rest.startswith(p):
                return k
    return 'other'


def norm_etag(e):
    return (e or '').strip().strip('"')


# ------------------------------------------------- the refs PUTs, by body
def refs_puts(run):
    return [r for r in run['puts'] if r['method'] == 'PUT' and r['key'] == run['refs_key']]


def diff_class(base, body):
    """What a refs body changed against its base -> (class, base head, new head)."""
    bh = base['refs'].get('head', (None, 0))[0]
    nh = body['refs'].get('head', (None, 0))[0]
    names = set(base['refs']) | set(body['refs'])
    other_refs = {n for n in names if n != 'head' and base['refs'].get(n) != body['refs'].get(n)}
    keys = set(base['meta']) | set(body['meta'])
    meta = {k for k in keys if base['meta'].get(k) != body['meta'].get(k)}
    publish = (any(n.startswith('snap/') for n in other_refs) or base['pins'] != body['pins']
               or any(k.startswith(PUBLISH_META) for k in meta))
    weird = ({n for n in other_refs if not n.startswith('snap/')}
             or {k for k in meta if k != CUT_ROW and not k.startswith(PUBLISH_META)})
    owner = base['owner'] != body['owner']
    if weird:
        return 'unclassified', bh, nh
    if bh != nh:
        return ('unclassified' if publish else 'swap'), bh, nh
    if publish and CUT_ROW not in meta:
        return 'publish', bh, nh
    if owner and not publish and CUT_ROW not in meta:
        return 'lease', bh, nh
    return 'unclassified', bh, nh


def commit_puts(run):
    """Commit hex -> the seq of its first ok commit-object PUT."""
    out = {}
    for r in run['puts']:
        if r['method'] == 'PUT' and r['outcome'] == 'ok' and \
                kind_of(r['key'], run['prefix'], run['refs_key']) == 'commit':
            out.setdefault(r['key'].rsplit('/', 1)[-1], r['seq'])
    return out


def classify(run, base_rule='etag'):
    """Each refs PUT -> {seq: {kind, base_head, new_head, base_seq}}, each against its base: the latest ok
    body before it whose ETag is its If-Match (where none is before it, the latest in the log; where none is
    in the log, the rig's error), the empty state for If-None-Match: *. base_rule 'seq' is ctl_seq_base's
    wrong rule: the last ok body before it in seq order."""
    out = {}
    puts = refs_puts(run)
    last_ok = None
    before = {}                                # ETag -> seq of the latest ok PUT so far
    anywhere = {}                              # ETag -> seq of the latest ok PUT in the log
    for r in puts:
        if r['outcome'] == 'ok':
            anywhere[norm_etag(r['etag'])] = r['seq']
    commit_ok = commit_puts(run)
    for r in puts:
        seq = r['seq']
        body = run['decoded'].get(seq)
        if base_rule == 'seq':
            base_seq = last_ok
            base = run['decoded'].get(base_seq) if base_seq is not None else EMPTY
        elif r['if_match'] == '*none*':
            base_seq, base = None, EMPTY
        else:
            want = norm_etag(r['if_match'])
            base_seq = before.get(want, anywhere.get(want))
            if r['if_match'] == '-' or base_seq is None:
                raise RigError(f"the refs PUT seq {seq} names If-Match {r['if_match']}, which no ok PUT of the "
                               'refs key in the log answered: a write that did not pass the proxy, or a lost line')
            base = run['decoded'].get(base_seq)
        if seq in run['incomplete'] or body is None or base is None:
            c = {'kind': 'unclassifiable', 'base_head': None, 'new_head': None}
        else:
            k, bh, nh = diff_class(base, body)
            if k == 'swap' and nh not in commit_ok:
                k = 'unclassified'             # head moved to a commit never PUT (window_same_cuts holds the order)
            c = {'kind': k, 'base_head': bh, 'new_head': nh}
        c['base_seq'] = base_seq
        out[seq] = c
        if r['outcome'] == 'ok':
            last_ok = seq
            before[norm_etag(r['etag'])] = seq
    return out


def swaps_of(run, cls):
    """Commit hex -> the seq of its swap: the first ok refs PUT whose head names it."""
    out = {}
    for r in refs_puts(run):
        c = cls[r['seq']]
        if r['outcome'] == 'ok' and c['kind'] == 'swap':
            out.setdefault(c['new_head'], r['seq'])
    return out


def first_refs_after_commit(run):
    """ctl_first_refs_swap's wrong rule: commit hex -> the first ok refs PUT after its commit PUT."""
    oks = [r['seq'] for r in refs_puts(run) if r['outcome'] == 'ok']
    out = {}
    for h, s in commit_puts(run).items():
        after = next((x for x in oks if x > s), None)
        if after is not None:
            out[h] = after
    return out


def prev_ok(run, seq):
    """The seq of the last ok refs PUT before seq, or None."""
    return max((r['seq'] for r in refs_puts(run) if r['outcome'] == 'ok' and r['seq'] < seq), default=None)


# ---------------------------------------------------------- the window
def window_of(run):
    """The window c1..cK from log and c0 -> list of hex, oldest first."""
    chain = list(reversed(run['log']))         # oldest first
    hexes = [c[0] for c in chain]
    if run['c0'] not in hexes:
        raise RigError(f"c0 {run['c0'][:16]} is not on head's chain")
    i = hexes.index(run['c0'])
    w = chain[i + 1:i + 1 + run['k']]
    if len(w) < run['k']:
        raise RigError(f"head's chain holds {len(w)} commits above c0, not K={run['k']}")
    for prev, c in zip(chain[i:], w):
        if c[1] != prev[0]:
            raise RigError(f'the log is not a chain at {c[0][:16]}')
    epochs = {c[3] for c in chain[i:i + 1 + run['k']]}
    if len(epochs) != 1:
        raise RigError(f'a change of epoch inside the window: {sorted(epochs)} (a restart or a take-over)')
    return [c[0] for c in w]


def attribute(run, cls, swaps, window, exclude=('lease', 'publish')):
    """Each window commit's PUTs: from the request after its predecessor's swap to its own swap, less the
    refs PUTs of a class in exclude -> {hex: [put]}, and the not-a-cut refs PUTs inside the window."""
    bounds = [run['c0']] + window
    out, beside = {}, []
    for prev, cur in zip(bounds, bounds[1:]):
        if prev not in swaps or cur not in swaps:
            raise RigError(f'no ok swap in the log for {(prev if prev not in swaps else cur)[:16]}')
        lo, hi = swaps[prev], swaps[cur]
        out[cur] = []
        for r in run['puts']:
            if r['method'] != 'PUT' or not lo < r['seq'] <= hi:
                continue
            if r['key'] == run['refs_key'] and cls[r['seq']]['kind'] in exclude:
                beside.append(r)
                continue
            out[cur].append(r)
    return out, beside


def segments_named(run, window):
    return {sid for h in window for sid, _ in run['maps'][h]['segments']}


def u_of(run, puts, named):
    """One cut's U by kind, lost and orphan bytes."""
    u = {k: 0 for k in KINDS}
    lost = orphan = orphan_commits = 0
    unclass = [0, 0]
    for r in puts:
        k = kind_of(r['key'], run['prefix'], run['refs_key'])
        u[k] += r['offered']
        if k == 'refs' and run['cls'].get(r['seq'], {}).get('kind') == 'unclassifiable':
            unclass[0] += 1
            unclass[1] += r['offered']
            lost += r['offered']
        elif r['outcome'] != 'ok':
            lost += r['offered']
        elif k == 'segment' and r['key'].rsplit('/', 1)[-1] not in named:
            orphan += r['offered']
        elif k == 'commit' and r['key'].rsplit('/', 1)[-1] not in run['window_set']:
            orphan_commits += 1
            lost += r['offered']
    return {'u': u, 'total': sum(u.values()), 'lost': lost, 'orphan': orphan, 'orphan_commits': orphan_commits,
            'unclass': unclass}


# ------------------------------------------------------------- the pins
def pin_segments(run, window):
    """u_segments_match: each segment a window commit names has an ok PUT whose received is its length."""
    by_key = {}
    for r in run['puts']:
        if r['method'] == 'PUT' and r['outcome'] == 'ok':
            by_key.setdefault(r['key'], []).append(r['received'])
    for h in window:
        for sid, ln in run['maps'][h]['segments']:
            got = by_key.get(f"{run['prefix']}seg/{sid}", [])
            if ln not in got:
                return False, f'commit {h[:16]} segment {sid}: length {ln}, ok PUTs of it received {got[:4]}'
    n = sum(len(run['maps'][h]['segments']) for h in window)
    return True, f'{n} segments of {len(window)} commits'


def pin_listing(run):
    """u_listing_match: each listed size is the last ok PUT of its key; no listed key without a PUT."""
    last, total = {}, 0
    for r in run['puts']:
        if r['method'] == 'PUT' and r['outcome'] == 'ok':
            last[r['key']] = r['received']
            total += r['received']
    listed = 0
    for key, size in run['listing']:
        listed += size
        if key not in last:
            return False, f'{key} is listed and no PUT of it is in the log'
        if last[key] != size:
            return False, f'{key} is listed at {size} bytes, its last ok PUT received {last[key]}'
    if listed > total:
        return False, f'the listing holds {listed} bytes, more than the {total} the ok PUTs received'
    return True, f"{len(run['listing'])} keys, {listed} bytes listed of {total} PUT"


def pin_total(run):
    puts = [r for r in run['puts'] if r['method'] == 'PUT']
    mine = (len(puts), sum(r['offered'] for r in puts), sum(r['received'] for r in puts),
            sum(r['wire'] for r in puts))
    if run['total'] is None:
        raise RigError('the proxy wrote no total line: it did not end on SIGTERM')
    return run['total'] == mine, f"proxy {run['total']}, judge {mine}"


def pin_one_swap(run, cls, swap_pick, window, charged, parents=None):
    """u_one_swap_per_commit (plan §3). parents: commit -> parent, read from each commit's own object
    (commits.tsv, `log --from`); the plant of the orphan fixture passes log's instead."""
    parents = run['commits'] if parents is None else parents
    for h in window:
        oks = [r['seq'] for r in refs_puts(run) if r['outcome'] == 'ok' and cls[r['seq']]['kind'] == 'swap'
               and cls[r['seq']]['new_head'] == h]
        if len(oks) != 1:
            return False, f'commit {h[:16]} has {len(oks)} ok swaps'
        s = swap_pick.get(h)
        if s is None or cls[s]['kind'] != 'swap' or cls[s]['new_head'] != h:
            got = cls.get(s, {}).get('kind') if s is not None else None
            return False, f'the swap taken for {h[:16]} (seq {s}) is a {got}, not a swap to it'
    for r in charged:
        if r['key'] != run['refs_key']:
            continue
        c = cls[r['seq']]
        if c['kind'] == 'unclassifiable':
            continue
        if c['kind'] != 'swap':
            return False, f"the refs PUT seq {r['seq']} ({r['outcome']}) is charged to a cut and is a {c['kind']}"
        parent = parents.get(c['new_head'], 'unreadable')
        if parent == 'unreadable':
            return False, f"the refs PUT seq {r['seq']} moves head to {c['new_head'][:16]}, whose object is unread"
        if parent != c['base_head']:
            return False, (f"the refs PUT seq {r['seq']} ({r['outcome']}) moves head from "
                           f"{str(c['base_head'])[:16]} to {c['new_head'][:16]}, whose parent is {str(parent)[:16]}")
    lo, hi = swap_pick.get(run['c0'], 0), swap_pick.get(window[-1], 0)
    bad = [s for s, c in cls.items() if c['kind'] == 'unclassified' and lo < s <= hi]
    if bad:
        return False, f'{len(bad)} refs PUTs in the window unclassified, the first seq {min(bad)}'
    return True, f'{len(window)} swaps, {sum(1 for r in charged if r["key"] == run["refs_key"])} refs PUTs charged'


def pin_refs_chain(run):
    oks = [r for r in refs_puts(run) if r['outcome'] == 'ok']
    for prev, cur in zip(oks, oks[1:]):
        if norm_etag(cur['if_match']) != norm_etag(prev['etag']):
            return False, f"the ok refs PUT seq {cur['seq']} names If-Match {cur['if_match']}, not seq " \
                          f"{prev['seq']}'s ETag {prev['etag']}"
    return True, f'{len(oks)} ok refs PUTs in order'


def pin_same_cuts(run, window, swaps, l_list):
    lo, hi = swaps.get(run['c0']), swaps.get(window[-1])
    if lo is None or hi is None:
        return False, 'c0 or cK has no swap'
    moves = []
    for r in refs_puts(run):
        c = run['cls'][r['seq']]
        if r['outcome'] == 'ok' and c['kind'] == 'swap' and lo < r['seq'] <= hi:
            moves.append(c['new_head'])
    if moves != window:
        return False, f'the head transitions ({len(moves)}) are not log\'s c1..cK ({len(window)})'
    if l_list != window:
        return False, "L's commits are not log's c1..cK"
    commit_ok = commit_puts(run)
    for h in window:
        if not commit_ok.get(h, hi + 1) < swaps[h]:
            return False, f'commit {h[:16]} has no ok commit PUT before its swap'
    return True, f'{len(window)} commits'


def seg_after_commit(run, window):
    """The rig's error: a segment of commit N PUT after commit/<N>."""
    commit_ok = commit_puts(run)
    for h in window:
        names = {f"{run['prefix']}seg/{sid}" for sid, _ in run['maps'][h]['segments']}
        for r in run['puts']:
            if r['method'] == 'PUT' and r['key'] in names and r['seq'] > commit_ok.get(h, 1 << 62):
                raise RigError(f"a segment of commit {h[:16]} was PUT (seq {r['seq']}) after its commit object")


def pin_map_agree(run, window):
    for h in window:
        if run['maps'][h]['rc'] != 0:
            return False, f"map of {h[:16]} ended with {run['maps'][h]['rc']}: {run['maps'][h].get('err', '')}"
    return True, f'{len(window)} commits'


def pin_map_within(run, window, maps=None):
    maps = maps or run['maps']
    for h in window:
        ok, detail = map_within(h, maps[h])
        if not ok:
            return False, detail
    return True, 'map_data_bytes <= segments BYTES for every commit'


def pin_l_within(run, window, ls=None):
    for h in window:
        f = run['facts'][h]
        lv = f['l'] if ls is None else ls[h]
        if lv > f['map']:
            return False, f'commit {h[:16]}: L {lv} > map {f["map"]}'
    return True, f'{len(window)} commits'


def pin_offsets(run, window):
    n = 0
    for h in window:
        f = run['facts'][h]
        if not f['vdev_clause']:
            return False, f'commit {h[:16]}: L counts a DVA of vdev {f["vdev_clause_bad"]}, not the data vdev'
        if f['verified']:
            v = f['verify']
            if v['bad'] or v['copies'] != f['dvas_nonzil'] or v['copies'] == 0:
                return False, (f"commit {h[:16]}: {v['bad']} of {v['copies']} copies fail their checksum at "
                               f"off + {replay_check.DVA_OFFSET:#x}; L counts {f['dvas_nonzil']} non-ZIL DVAs")
            n += 1
    if n == 0:
        return False, 'no commit was verified'
    return True, f'{n} commits verified at off + {replay_check.DVA_OFFSET:#x}'


def pin_from_bucket(run, window):
    for h in window:
        if not run['facts'][h]['from_bucket']:
            return False, f'the image of {h[:16]} is not `get --commit` naming it'
    return True, f'{len(window)} images read back by hash'


def pin_zdb(run, window):
    for h in window:
        f = run['facts'][h]
        if f['zdb_verdict']:
            return False, f'commit {h[:16]}: {f["zdb_verdict"]}'
    return True, f'{len(window)} traversals, leak check clean on the data vdev'


CATCHUP_KEYS = ('state', 'head_group', 'aged_group', 'seconds', 'limit', 'put_lines', 'proxy_notes')
HIT_COUNTERS = ('cuts', 'uploaded', 'cuts_replaced', 'cuts_abandoned', 'upload_errors')
CATCHUP_STATES = ('opened', 'bound_hit', 'store_full')
STORE_KEYS = ('state', 'phase', 'cause', 'fs_free', 'reserve', 'floor', 'bucket', 'cap', 'limit', 'n507', 'put_lines',
              'proxy_notes')
FIRST_CUT_HIGH = (11, 10)      # window_first_cut_high: c1's U above 11/10 of its L (the lead's answer on #306)


def read_catchup(dirn):
    """catchup.txt -> dict: how the window's opening ended, `opened`, `bound_hit` (the lead's ruling on #303)
    or `store_full` (docs/skyzfs-m4-t0c-plan.md §2)."""
    path = os.path.join(dirn, 'catchup.txt')
    if not os.path.exists(path):
        raise RigError("no catchup.txt: how the window's opening ended is not recorded")
    c = {}
    for ln in read_lines(path):
        w = ln.split('\t')
        if len(w) != 2 or w[0] not in CATCHUP_KEYS:
            raise RigError(f'a catchup.txt line the judge cannot read: {ln[:120]}')
        c[w[0]] = w[1] if w[0] == 'state' else int(w[1]) if w[1].lstrip('-').isdigit() else None
    missing = [k for k in CATCHUP_KEYS if c.get(k) is None]
    if missing or c['state'] not in CATCHUP_STATES:
        raise RigError(f"catchup.txt lacks {', '.join(missing) or 'a known state'}")
    return c


def pin_catchup(c):
    """catchup_bound_hit: PASS when the window opened (head's group past G within the limit), HIT when the
    limit passed with head's group not past G; FAIL when the record does not bear its state out."""
    h, g, sec, lim = c['head_group'], c['aged_group'], c['seconds'], c['limit']
    if c['state'] == 'opened':
        if h > g and sec <= lim:
            return 'PASS', f'the window opened after {sec} s: head group {h} past G {g}'
        return 'FAIL', f'an opening recorded with head group {h} and G {g} after {sec} s (limit {lim} s)'
    if c['state'] == 'store_full':
        return 'NOT MEASURED', f'the store filled after {sec} s, head group {h} against G {g}: no window'
    if h <= g and sec >= lim:
        return 'HIT', (f'NOT MEASURED (uploader did not catch up within {lim // 60} min): head group {h} '
                       f'never passed G {g}')
    return 'FAIL', f'a bound recorded with head group {h} and G {g} after {sec} s (limit {lim} s)'


def pin_after_catchup(run, window):
    """window_after_catchup: c0's group is past the pool's last group at the aging's end, so c1 .. cK are
    cuts of the window's load and not the aging's backlog (Q1: steady cuts of an aged pool)."""
    groups = {c[0]: c[2] for c in run['log']}
    g, ga = groups.get(run['c0']), run['aged_group']
    if g is None or not g.isdigit():
        return False, f"c0 {run['c0'][:16]} has no group in the log"
    if int(g) <= ga:
        return False, f"c0 {run['c0'][:16]} is of group {g}, not past the aging's last group {ga}"
    return True, (f"c0 of group {g} past the aging's last group {ga}; c1 .. cK groups "
                  f"{groups.get(window[0])} .. {groups.get(window[-1])}")


def read_store(dirn):
    """store.txt -> dict (docs/skyzfs-m4-t0c-plan.md §2)."""
    path = os.path.join(dirn, 'store.txt')
    if not os.path.exists(path):
        raise RigError("no store.txt: the store's room is not recorded")
    s = {}
    for ln in read_lines(path):
        w = ln.split('\t')
        if len(w) != 2 or w[0] not in STORE_KEYS:
            raise RigError(f'a store.txt line the judge cannot read: {ln[:120]}')
        s[w[0]] = w[1] if w[0] in ('state', 'phase', 'cause') else int(w[1]) if w[1].isdigit() else None
    missing = [k for k in STORE_KEYS if s.get(k) is None]
    if (missing or s['state'] not in ('room', 'full') or s['phase'] not in ('catchup', 'window', 'after_ck')
            or s['cause'] not in ('none', 'cap', 'floor', '507') or (s['state'] == 'full') != (s['cause'] != 'none')):
        raise RigError(f"store.txt lacks {', '.join(missing) or 'a known state, phase or cause'}")
    return s


def full_before_ck(s):
    return s['state'] == 'full' and s['phase'] != 'after_ck'


PHASE_WORDS = {'catchup': 'in the catch-up', 'window': 'in the window', 'after_ck': 'after cK'}


def store_words(s):
    return (f"{s['cause']} {PHASE_WORDS[s['phase']]}: bucket {s['bucket']} bytes against {s['limit']} "
            f"(cap {s['cap']}), fs_free {s['fs_free']} against the floor {s['floor']} (reserve {s['reserve']}), "
            f"{s['n507']} PUTs refused 507")


def refused_507(run, lo=0, hi=None):
    return [r for r in run['puts'] if r['method'] == 'PUT' and r['outcome'] == 'refused' and r['status'] == '507'
            and lo < r['seq'] and (hi is None or r['seq'] <= hi)]


def pin_store_room(run, swaps, window):
    """store_room: the store had room through cK: store.txt is `room`, or full only after cK, and no PUT before
    cK's swap was refused 507 (docs/skyzfs-m4-t0c-plan.md §2)."""
    s = run['store']
    early = refused_507(run, hi=swaps.get(window[-1], 0))
    if early:
        return False, (f"{len(early)} PUTs before cK's swap refused 507 (the first seq {early[0]['seq']}), "
                       f"store.txt {s['state']}")
    if s['state'] == 'full' and s['phase'] != 'after_ck':
        return False, f"store.txt records a full store before cK ({store_words(s)}), yet the window was read"
    if s['state'] == 'full':
        return True, f'room through cK; after it: {store_words(s)} (the seed is given up)'
    return True, f"room at the last check, {PHASE_WORDS[s['phase']]}: bucket {s['bucket']} of {s['limit']}"


def pin_clear_of_catchup(run):
    """window_clear_of_catchup: c0 is T, the tail: its parent is B, the first commit on head's chain whose group
    is past G, so the window opens one commit after the catch-up (docs/skyzfs-m4-t0c-plan.md §1)."""
    by = {c[0]: c for c in run['log']}
    ga = run['aged_group']

    def group(h):
        c = by.get(h)
        return int(c[2]) if c is not None and c[2].isdigit() else None
    c0 = run['c0']
    if c0 not in by:
        return False, f"c0 {c0[:16]} is not on head's chain"
    b = by[c0][1]
    if b is None or group(b) is None:
        return False, f'c0 {c0[:16]} has no parent with a group'
    if group(b) <= ga:
        return False, f"c0's parent {b[:16]} is of group {group(b)}, not past G {ga}: the window holds the tail"
    gp = by[b][1] if b in by else None
    if gp is not None and (group(gp) is None or group(gp) > ga):
        return False, (f"c0's grandparent {gp[:16]} is of group {group(gp)}, past G {ga}: the window opens more "
                       f"than one commit after the catch-up")
    return True, f"c0 {c0[:16]} (group {group(c0)}) is the child of B {b[:16]}, the first commit past G {ga}"


def tail_rows(run, cls, swaps):
    """The tail T (c0): its own lines, never in the window's ratio (docs/skyzfs-m4-t0c-plan.md §1)."""
    c0 = run['c0']
    by = {c[0]: c for c in run['log']}
    b = by[c0][1] if c0 in by else None
    if b is None or b not in swaps or c0 not in swaps:
        return [(n, 'INFO', 'n/a', f'c0 {c0[:16]} has no swapped parent (window_clear_of_catchup says why)')
                for n in ('tail_u', 'tail_l', 'tail_map', 'tail_groups', 'tail_ratio')]
    if c0 not in run['facts']:
        raise RigError(f'no facts of the tail {c0[:16]}: it is read back for tail_l')
    u = sum(r['offered'] for r in run['puts'] if r['method'] == 'PUT' and swaps[b] < r['seq'] <= swaps[c0]
            and not (r['key'] == run['refs_key'] and cls[r['seq']]['kind'] in ('lease', 'publish')))
    lv = run['facts'][c0]['l']
    gb, gt = by[b][2], by[c0][2]
    lo = int(gb) + 1 if gb.isdigit() else '?'
    return [('tail_u', 'INFO', u, f"the tail {c0[:16]}: offered bytes from B's swap to its own; not in ratio_window"),
            ('tail_l', 'INFO', lv, ''),
            ('tail_map', 'INFO', run['maps'][c0]['map_data'] if c0 in run['maps'] else 'n/a', 'map_data_bytes'),
            ('tail_groups', 'INFO', f'{lo} .. {gt}', "B's group + 1 .. the tail's group"),
            ('tail_ratio', 'INFO', f'{u / lv:.3f}' if lv > 0 else 'n/a', 'U / L of the tail')]


def first_cut_rows(run, window, cuts):
    """window_first_cuts: the ratios of c1..c4; window_first_cut_high when c1's is above 1.10 (INFO)."""
    shown = []
    for i, h in enumerate(window[:4], 1):
        u, lv = cuts[h]['total'], run['facts'].get(h, {}).get('l', 0)
        shown.append(f'c{i} ' + (f'{u / lv:.3f}' if lv > 0 else 'n/a'))
    out = [('window_first_cuts', 'INFO', ', '.join(shown), "U / L of the window's first cuts")]
    u, lv = cuts[window[0]]['total'], run['facts'].get(window[0], {}).get('l', 0)
    num, den = FIRST_CUT_HIGH
    if lv > 0 and u * den > lv * num:
        out.append(('window_first_cut_high', 'INFO', f'{u / lv:.3f}',
                    f"c1 {window[0][:16]}, the window's first cut, above {num / den:.2f}: not a failure"))
    return out


def backlog_rows(run, cls, swaps):
    """The catch-up's commits (backlog.txt: above head at the aging's end, up to the first past its last
    group), reported beside the window and never in its ratio."""
    parents = {c[0]: c[1] for c in run['log']}
    groups = {c[0]: c[2] for c in run['log']}
    hs = run['backlog']
    u = orphan = lost = mapb = 0
    for h in hs:
        if h not in swaps:
            raise RigError(f'no ok swap in the log for the backlog commit {h[:16]}')
        m = run['maps'].get(h)
        if m is None or m['rc'] != 0:
            raise RigError(f'no map of the backlog commit {h[:16]}')
        p = parents.get(h)
        lo = swaps.get(p, 0) if p else 0
        named = {sid for sid, _ in m['segments']}
        for r in run['puts']:
            if r['method'] != 'PUT' or not lo < r['seq'] <= swaps[h]:
                continue
            if r['key'] == run['refs_key'] and cls[r['seq']]['kind'] in ('lease', 'publish'):
                continue
            u += r['offered']
            if r['outcome'] != 'ok':
                lost += r['offered']
            elif (kind_of(r['key'], run['prefix'], run['refs_key']) == 'segment'
                  and r['key'].rsplit('/', 1)[-1] not in named):
                orphan += r['offered']
        mapb += m['map_data']
    span = (f"{hs[0][:16]} (group {groups.get(hs[0])}) .. {hs[-1][:16]} (group {groups.get(hs[-1])})"
            if hs else 'none')
    note = f"the catch-up after the aging (last group {run['aged_group']}): {span}; not in ratio_window"
    return [('backlog_u', 'INFO', u, note), ('backlog_commits', 'INFO', len(hs), ''),
            ('backlog_orphan', 'INFO', orphan, "ok segment PUTs the backlog's commits do not name"),
            ('backlog_lost', 'INFO', lost, ''),
            ('backlog_map', 'INFO', mapb, "map_data_bytes of the backlog's commits")]


def one_holder(run, seqs, renewals):
    """Whether the refs bodies SEQS name one lease: the same holder at the same epoch, the expiry apart, and
    each of RENEWALS among them sets an expiry above 0. A take changes the holder or the epoch; a release
    keeps both and sets the expiry to 0 (skynbd-refs, lease::release). None in SEQS is the empty state."""
    owners = {s: (run['decoded'].get(s) or EMPTY)['owner'] for s in seqs}
    first = owners[seqs[0]]
    return (all(o is not None and o[:-1] == first[:-1] for o in owners.values())
            and all(owners[s][-1].isdigit() and int(owners[s][-1]) > 0 for s in renewals))


HOLDERS = ('the lease is not one holder\'s at one epoch over the refused PUT, its base, its winner and its retry, '
           'or a renewal among them is a release')


def refused_swaps(run, cls, swaps, h, bad, used=None):
    """Which of BAD, the PUTs charged to cut H that are not ok and no planned fault, are H's swap refused 412
    behind a lease renewal: the renewal took the refs version the swap was built on, the store refused the
    swap, and the uploader read the refs again and swapped -> (those, [(put, why not)]). A renewal accounts
    for one refusal: the uploader reads the refs again after each. used: the seqs of the renewals already
    taken by another cut's refusals, added to here."""
    renewals = [r for r in refs_puts(run) if r['outcome'] == 'ok' and cls[r['seq']]['kind'] == 'lease']
    landed = run['decoded'].get(swaps[h])
    matched, rest = [], []
    used = set() if used is None else used
    for r in bad:
        c = cls.get(r['seq'], {'kind': kind_of(r['key'], run['prefix'], run['refs_key'])})
        if c['kind'] != 'swap':
            rest.append((r, f"not a swap ({c['kind']})"))
            continue
        if r['outcome'] != 'refused' or r['status'] != '412':
            rest.append((r, f"a swap {r['outcome']} {r['status']}, not refused 412"))
            continue
        # seq is given when a request's head is read, so the renewal may be the later of the two; it must
        # have begun before the refusal was answered.
        won = next((w for w in renewals if w['seq'] not in used and w['ns_begin'] < r['ns_end']
                    and cls[w['seq']]['base_seq'] == c['base_seq']), None)
        if won is None:
            rest.append((r, 'a swap refused 412, and no ok renewal of its own took its refs version'))
            continue
        # The retry is H's own swap: the same head and rows, the owner's expiry apart.
        body = run['decoded'][r['seq']]
        if any(body[k] != landed[k] for k in ('refs', 'pins', 'meta')):
            rest.append((r, f"a swap to {(c['new_head'] or 'none')[:16]} refused 412, and no ok retry of it in "
                            'its cut'))
            continue
        if not one_holder(run, (r['seq'], c['base_seq'], won['seq'], swaps[h]), (won['seq'],)):
            rest.append((r, f'a swap refused 412, and {HOLDERS}'))
            continue
        used.add(won['seq'])
        matched.append(r)
    return matched, rest


def refused_races(run, bad):
    """Which of BAD, PUTs refused 412 before a full store stopped the run, lost the refs version to the
    uploader's own other writer -> (those, [(put, why not)]). A cut's swap and the lease's renewal are two
    conditional writes of one object, and the loser reads it again and writes again: no fault, and nothing of
    the store. A swap: as refused_swaps, its own retry ok after it. A renewal: an ok swap took its version,
    and the next lease write after it is ok and its retry. All four bodies of a race (the refused PUT, its
    base, its winner, its retry) name one holder at one epoch: a release or a take is no renewal. One winner
    accounts for one refusal. Everything else is in the rest."""
    if not bad:
        return [], []
    cls = classify(run)
    swaps = swaps_of(run, cls)
    oks = [r for r in refs_puts(run) if r['outcome'] == 'ok']
    matched, rest, used, by = [], [], set(), {}
    for r in bad:
        c = cls.get(r['seq'], {'kind': kind_of(r['key'], run['prefix'], run['refs_key'])})
        if c['kind'] == 'swap':
            if r['seq'] < swaps.get(c['new_head'], 0):
                by.setdefault(c['new_head'], []).append(r)
            else:
                rest.append((r, f"a swap to {c['new_head'][:16]} refused 412, and no ok swap to it after"))
        elif c['kind'] == 'lease':
            won = next((w for w in oks if w['seq'] not in used and cls[w['seq']]['kind'] == 'swap'
                        and w['ns_begin'] < r['ns_end'] and cls[w['seq']]['base_seq'] == c['base_seq']), None)
            if won is None:
                rest.append((r, 'a renewal refused 412, and no ok swap of its own took its refs version'))
                continue
            again = next((w['seq'] for w in oks if w['seq'] > r['seq'] and cls[w['seq']]['kind'] == 'lease'), None)
            if again is None:
                rest.append((r, 'a renewal refused 412, and no ok renewal after it'))
            elif not one_holder(run, (r['seq'], c['base_seq'], won['seq'], again), (r['seq'], again)):
                rest.append((r, f'a renewal refused 412, and {HOLDERS}'))
            else:
                used.add(won['seq'])
                matched.append(r)
        else:
            rest.append((r, f"not a swap or a renewal ({c['kind']})"))
    for h, rs in by.items():
        m, x = refused_swaps(run, cls, swaps, h, rs, used)
        matched += m
        rest += x
    return matched, rest


def pin_lost(run, cls, swaps, window, figure=None):
    """u_lost_attributed: the two faults of the ctl_lost phase, after cK's swap. The bytes charged as lost to
    each cut that met one equal the faults' plus those of its swaps refused 412 behind a lease renewal.
    figure: {hex: bytes} in place of a cut's charged bytes (ctl_lost_figure) -> (ok, detail, None or
    {'figures': {hex: the bytes charged}, 'swaps': the refused swaps})."""
    if not run['lost_phase']:
        raise RigError('the ctl_lost phase did not run (no lost-phase.txt)')
    hi = swaps[window[-1]]
    bad = [r for r in run['puts'] if r['method'] == 'PUT' and r['seq'] > hi and r['outcome'] != 'ok'
           and kind_of(r['key'], run['prefix'], run['refs_key']) == 'segment'
           and not (r['outcome'] == 'refused' and r['status'] == '507')]      # the store's: ratio_seed says so
    ab = [r for r in bad if r['outcome'] == 'aborted']
    rf = [r for r in bad if r['outcome'] == 'refused']
    if len(ab) != 1 or len(rf) != 1 or len(bad) != 2:
        return False, f'{len(ab)} aborted and {len(rf)} refused segment PUTs after cK, not one each', None
    a, f = ab[0], rf[0]
    # put_count.py stops an aborted PUT at half its object (1 byte when it
    # declares none).
    half = a['offered'] // 2 if a['offered'] > 0 else 1
    if a['received'] != half:
        return False, f"the aborted PUT received {a['received']} of {a['offered']}, not half", None
    if f['received'] != f['offered'] or f['status'] != '503':
        return False, f"the refused PUT received {f['received']} of {f['offered']}, status {f['status']}", None
    oks = sorted((s, h) for h, s in swaps.items() if s > hi)
    per = {}
    for x in (a, f):
        after = [h for s, h in oks if s > x['seq']]
        if not after:
            return False, f"no swap after the faulted PUT seq {x['seq']}: its cut never committed", None
        per.setdefault(after[0], []).append(x)
        # The retry must be ok before the swap that published the cut.
        retry = [r for r in run['puts'] if r['method'] == 'PUT' and r['key'] == x['key']
                 and x['seq'] < r['seq'] < swaps[after[0]] and r['outcome'] == 'ok' and r['received'] == x['offered']]
        if not retry:
            return False, f"the SDK's retry of {x['key']} is not ok in the log before its cut's swap", None
    figures, raced = {}, []
    for h, xs in per.items():
        prev = max(s for s in swaps.values() if s < swaps[h])
        bad = [r for r in run['puts'] if r['method'] == 'PUT' and prev < r['seq'] <= swaps[h] and r['outcome'] != 'ok'
               and not (r['key'] == run['refs_key'] and cls[r['seq']]['kind'] in ('lease', 'publish'))]
        figures[h] = sum(r['offered'] for r in bad)
        matched, rest = refused_swaps(run, cls, swaps, h, [r for r in bad if all(r is not x for x in xs)])
        raced += matched
        lost = (figure or figures)[h]
        faults, behind = sum(x['offered'] for x in xs), sum(r['offered'] for r in matched)
        if rest or lost != faults + behind:
            return False, (f'the cut {h[:16]} is charged {lost} lost bytes, the faults offered {faults} and '
                           f'{swaps_said(matched)}'
                           + ''.join(f"; seq {r['seq']}, {r['offered']} bytes: {why}" for r, why in rest[:3])), None
    return True, (f"aborted {a['received']}/{a['offered']}, refused {f['received']}/{f['offered']}, both charged "
                  f"to the cut in progress, both retried ok; {swaps_said(raced)}"), {'figures': figures, 'swaps': raced}


def swaps_said(matched):
    return f"swaps refused 412 behind a lease renewal: {len(matched)}, {sum(r['offered'] for r in matched)} bytes"


def lost_figure_control(run, cls, swaps, window, seen):
    """ctl_lost_figure: each cut's lost bytes off by one refs PUT either way, then its commit object's PUT
    refused 412, a loss that nothing planned -> (caught, detail)."""
    missed = []
    for h, v in seen['figures'].items():
        n = next(r['offered'] for r in run['puts'] if r['seq'] == swaps[h])
        for d in (n, -n):
            if pin_lost(run, cls, swaps, window, {**seen['figures'], h: v + d})[0]:
                missed.append(f'{h[:16]} charged {d:+d}')
        key = f"{run['prefix']}commit/{h}"
        puts = [dict(r, outcome='refused', status='412') if r['key'] == key and r['method'] == 'PUT' else r
                for r in run['puts']]
        if pin_lost({**run, 'puts': puts}, cls, swaps, window)[0]:
            missed.append(f'{h[:16]} with its commit object refused 412')
    return not missed, ('the lost bytes off by one refs PUT either way, and a commit object refused 412: '
                        'u_lost_attributed ' + ('FAIL' if not missed else 'PASS on ' + ', '.join(missed)))


# ------------------------------------------------- one commit's facts
def vdev_ids(text):
    """`zdb -C` -> (data vdev id, log vdev id), from the top-level children of vdev_tree: each child's own
    keys are the lines at the indentation of the first line under its `children[N]:`."""
    lines = [ln for ln in text.splitlines() if ln.strip()]
    start = next((i for i, ln in enumerate(lines) if ln.strip() == 'vdev_tree:'), None)
    if start is None:
        raise RigError('zdb -C printed no vdev_tree')

    def depth(ln):
        return len(ln) - len(ln.lstrip())
    base = depth(lines[start])
    kids, i = [], start + 1
    top = None
    while i < len(lines) and depth(lines[i]) > base:
        ln = lines[i]
        if re.match(r'children\[\d+\]:$', ln.strip()) and (top is None or depth(ln) == top):
            top = depth(ln)
            kid, j = {}, i + 1
            own = depth(lines[j]) if j < len(lines) else 0
            while j < len(lines) and depth(lines[j]) > top:
                if depth(lines[j]) == own and ':' in lines[j]:
                    k, v = lines[j].strip().split(':', 1)
                    kid.setdefault(k, v.strip())
                j += 1
            kids.append(kid)
            i = j
            continue
        i += 1
    data = [int(c['id']) for c in kids if c.get('is_log') == '0' and 'id' in c]
    log = [int(c['id']) for c in kids if c.get('is_log') == '1' and 'id' in c]
    if len(data) != 1 or len(log) != 1 or len(kids) != 2:
        raise RigError(f'zdb -C shows {len(data)} data vdevs, {len(log)} log vdevs and {len(kids)} children, '
                       'not one of each')
    return data[0], log[0]


LEAK_RE = re.compile(r'leaked space: vdev (\d+), offset (0x[0-9a-f]+), size (\d+)')


def merge(ranges):
    out = []
    for lo, hi in sorted(ranges):
        if out and lo <= out[-1][1]:
            out[-1][1] = max(out[-1][1], hi)
        else:
            out.append([lo, hi])
    return [tuple(x) for x in out]


def overlap(a, b):
    """Bytes of the intersection of two sorted, merged lists of [lo, hi): a sweep."""
    i = j = n = 0
    while i < len(a) and j < len(b):
        lo, hi = max(a[i][0], b[j][0]), min(a[i][1], b[j][1])
        if lo < hi:
            n += hi - lo
        if a[i][1] < b[j][1]:
            i += 1
        else:
            j += 1
    return n


def counted_dvas(bps, data_vdev, filt=True):
    """The DVAs L counts: (vdev, device range, is ZIL) of every copy, filtered to the data vdev."""
    out = []
    for bp in bps:
        for v, off, asize in bp['dvas']:
            if filt and v != data_vdev:
                continue
            out.append((v, off + replay_check.DVA_OFFSET, off + replay_check.DVA_OFFSET + asize,
                        bp['type'] == 'ZIL intent log'))
    return out


def filtered_bps(bps, data_vdev):
    out = []
    for bp in bps:
        d = [x for x in bp['dvas'] if x[0] == data_vdev]
        if d:
            b = dict(bp)
            b['dvas'] = d
            out.append(b)
    return out


def verify_copies(image, bps, offset):
    """replay_check.bad_copies with DVA_OFFSET taken as offset (ctl_offset plants 0)."""
    keep = replay_check.DVA_OFFSET
    replay_check.DVA_OFFSET = offset
    try:
        return replay_check.bad_copies(image, bps)
    finally:
        replay_check.DVA_OFFSET = keep


def commit_facts(dirn, h, image, verify):
    """The facts of commit h, its image on disk -> dict (written to facts/h.json)."""
    get_rc = int((read_text(os.path.join(dirn, 'get', f'{h}.rc'), '2') or '2').strip())
    get_txt = read_text(os.path.join(dirn, 'get', f'{h}.txt'), '')
    if get_rc == 3:
        raise RigError(f'get --commit {h[:16]} found no commit: GC (none runs on main), or a wrong hash')
    if get_rc != 0:
        raise RigError(f'get --commit {h[:16]} ended with {get_rc}: {get_txt.strip()[-200:]}')
    m = re.search(r'^read\tcommit\t([0-9a-f]{64})\t(\d+)$', get_txt, re.M)
    from_bucket = bool(m and m.group(1) == h and os.path.exists(image)
                       and os.path.getsize(image) == int(m.group(2)))
    size = int(m.group(2)) if m else os.path.getsize(image)
    mp = parse_map(read_text(os.path.join(dirn, 'map', f'{h}.tsv'), ''))
    data_vdev, log_vdev = vdev_ids(read_text(os.path.join(dirn, 'zdbc', f'{h}.txt'), ''))
    zrc = int((read_text(os.path.join(dirn, 'zdb', f'{h}.rc'), '2') or '2').strip())
    text = read_text(os.path.join(dirn, 'zdb', f'{h}.txt'), '')
    if zrc in replay_check.RIG_RC or (zrc >= 128 and zrc != 134):
        raise RigError(f'zdb -bbbbb on {h[:16]}: exit {zrc}: {text.strip()[-200:]}')
    b = replay_check.zdb_blocks(text)
    if b['unread']:
        raise RigError(f'zdb printed a block pointer the judge cannot read: {b["unread"][0]}')
    if b['bp_count'] is None or b['ganged_count'] is None:
        raise RigError(f'zdb printed no block counts for {h[:16]}')
    if len(b['bps']) + b['embedded'] != b['bp_count']:
        raise RigError(f"the list of block pointers of {h[:16]} is not complete: {len(b['bps'])} + "
                       f"{b['embedded']} embedded, zdb counted {b['bp_count']}")
    if b['ganged'] or b['ganged_count']:
        raise RigError(f"{b['ganged_count']} ganged blocks in {h[:16]}: read the members from the gang header "
                       '(plan §6, Q-6)')
    leaks = [(int(v), int(o, 16), int(n)) for v, o, n in LEAK_RE.findall(text)]
    zdb_verdict = ''
    if zrc == 134:
        zdb_verdict = 'zdb aborted (signal 6) on the copy'
    elif zrc:
        if any(v == data_vdev for v, _, _ in leaks):
            zdb_verdict = f'zdb reports {sum(1 for x in leaks if x[0] == data_vdev)} leaks on the data vdev'
        elif not leaks:
            said = [ln.strip()[:160] for ln in text.splitlines() if re.search(r'rror|leak|mismatch|!=', ln)][:2]
            zdb_verdict = f'zdb exit {zrc}: ' + ' | '.join(said)
    dv = counted_dvas(b['bps'], data_vdev)
    alloc = merge((lo, hi) for _, lo, hi, _ in dv)
    runs = merge((o, o + n) for o, n, _ in mp['runs'])
    lbl = merge([(0, LABEL_FRONT), (max(0, size - LABEL_BACK), size)])
    facts = {
        'commit': h, 'size': size, 'data_vdev': data_vdev, 'log_vdev': log_vdev,
        'l': overlap(runs, alloc), 'alloc': sum(hi - lo for lo, hi in alloc), 'map': sum(hi - lo for lo, hi in runs),
        'map_data': mp['map_data'], 'label': overlap(runs, lbl), 'ganged': b['ganged_count'],
        'bps': len(b['bps']), 'dvas': len(dv), 'dvas_nonzil': sum(1 for x in dv if not x[3]),
        'log_vdev_dvas': sum(1 for bp in b['bps'] for v, _, _ in bp['dvas'] if v == log_vdev),
        'leaks_data': sum(1 for x in leaks if x[0] == data_vdev),
        'leaks_log': sum(1 for x in leaks if x[0] == log_vdev),
        'zdb_rc': zrc, 'zdb_verdict': zdb_verdict, 'from_bucket': from_bucket, 'verified': bool(verify),
        'vdev_clause': all(v == data_vdev for v, _, _, _ in dv),
        'vdev_clause_bad': next((v for v, _, _, _ in dv if v != data_vdev), None),
    }
    # ctl_logvdev: the filter off, with the log vdev's DVAs in the list
    # (relabelled copies of data-vdev blocks where the list has none).
    plant = b['bps']
    if not facts['log_vdev_dvas']:
        extra = []
        for bp in b['bps'][:8]:
            x = dict(bp)
            x['dvas'] = [(log_vdev, off, asz) for _, off, asz in bp['dvas']]
            x['type'] = 'ZIL intent log'
            extra.append(x)
        plant = b['bps'] + extra
    pv = counted_dvas(plant, data_vdev, filt=False)
    facts['ctl_logvdev_caught'] = not all(v == data_vdev for v, _, _, _ in pv)
    if verify:
        fb = filtered_bps(b['bps'], data_vdev)
        for bp in fb:
            if bp['type'] == 'ZIL intent log':
                continue
            if bp['checksum'] != 'fletcher4' or not bp['little_endian']:
                raise RigError(f'a block whose checksum the judge cannot compute: {bp["line"]}')
        c, bad = verify_copies(image, fb, replay_check.DVA_OFFSET)
        facts['verify'] = {'copies': c['copies'], 'bad': len(bad), 'first_bad': bad[0] if bad else None}
        c0, bad0 = verify_copies(image, fb, 0)
        facts['ctl_offset'] = {'copies': c0['copies'], 'bad': len(bad0)}
    return facts


# ------------------------------------------------------------ the judge
def read_bodies(run, dirn, whole=True):
    """run['decoded'] {seq: the refs body's state, or None} and run['incomplete'], from refs-bodies and
    refs-decoded. whole: every body was kept and decoded, or it is the rig's error; otherwise (a run stopped
    by a full store, its bodies decoded while the proxy still ran) a body with no decoding is None, which
    classify calls unclassifiable."""
    run['decoded'], run['incomplete'] = {}, set()
    bodies = os.path.join(dirn, 'refs-bodies')
    for r in refs_puts(run):
        s = r['seq']
        if whole and not os.path.exists(os.path.join(bodies, f'{s}.bin')):
            raise RigError(f'the body of refs PUT seq {s} was not kept')
        if os.path.exists(os.path.join(bodies, f'{s}.incomplete')) or r['received'] < r['offered']:
            run['incomplete'].add(s)
        rc = (read_text(os.path.join(dirn, 'refs-decoded', f'{s}.rc'), '') or '').strip()
        if rc == '0':
            run['decoded'][s] = decoded_state(read_lines(os.path.join(dirn, 'refs-decoded', f'{s}.tsv')))
        elif rc == '4' or not whole:
            run['decoded'][s] = None
        else:
            raise RigError(f'decode-refs of seq {s} ended with {rc or "nothing"}')


def load(dirn):
    puts, total = read_put_log(os.path.join(dirn, 'put-log.tsv'))
    refs_key = (read_text(os.path.join(dirn, 'refs-key.txt'), '') or '').strip()
    if not refs_key.endswith('/refs'):
        raise RigError(f'refs-key.txt names {refs_key!r}, not a refs key')
    run = {'dir': dirn, 'puts': puts, 'total': total, 'refs_key': refs_key, 'prefix': refs_key[:-len('refs')]}
    unsup = [r for r in puts if r['outcome'] == 'unsupported']
    if unsup:
        raise RigError(f"the proxy could not carry {len(unsup)} requests (502 unsupported), the first seq "
                       f"{unsup[0]['seq']}")
    read_bodies(run, dirn)
    run['commits'] = {}
    for ln in read_lines(os.path.join(dirn, 'commits.tsv')):
        w = ln.split('\t')
        if w[0] == 'unreadable' and len(w) == 2:
            run['commits'][w[1]] = 'unreadable'
        elif w[0] == 'commit' and len(w) == 5:
            run['commits'][w[1]] = None if w[2] == 'none' else w[2]
        else:
            raise RigError(f'a commits.tsv line the judge cannot read: {ln[:120]}')
    run['log'] = parse_log(read_lines(os.path.join(dirn, 'log.tsv')))
    run['c0'] = (read_text(os.path.join(dirn, 'c0.txt'), '') or '').strip()
    run['k'] = int((read_text(os.path.join(dirn, 'k.txt'), '0') or '0').strip())
    if run['k'] < 1:
        raise RigError('k.txt names no K')
    run['maps'], run['facts'] = {}, {}
    for name in os.listdir(os.path.join(dirn, 'map')) if os.path.isdir(os.path.join(dirn, 'map')) else []:
        if name.endswith('.rc'):
            h = name[:-3]
            rc = int(read_text(os.path.join(dirn, 'map', name)).strip())
            text = read_text(os.path.join(dirn, 'map', f'{h}.tsv'), '')
            m = parse_map(text) if rc == 0 else {'runs': [], 'segments': [], 'seg_bytes': 0, 'map_data': 0,
                                                    'stored': False}
            m['rc'] = rc
            m['err'] = (read_text(os.path.join(dirn, 'map', f'{h}.err'), '') or '').strip()[-200:]
            run['maps'][h] = m
    fd = os.path.join(dirn, 'facts')
    for name in os.listdir(fd) if os.path.isdir(fd) else []:
        if name.endswith('.json'):
            with open(os.path.join(fd, name)) as f:
                run['facts'][name[:-5]] = json.load(f)
    lst = os.path.join(dirn, 'listing.tsv')
    if not os.path.exists(lst):
        raise RigError('no listing.tsv')
    run['listing'] = [(w[0], int(w[1])) for w in (ln.split('\t') for ln in read_lines(lst))]
    run['status_open'] = parse_status(read_text(os.path.join(dirn, 'status-open.txt'), ''))
    run['status_close'] = parse_status(read_text(os.path.join(dirn, 'status-close.txt'), ''))
    # 1 where the volume is encrypted (status version 32); absent before it, on a plain volume.
    run['encrypted'] = run['status_close'].get('encryption') == '1'
    for h, m in run['maps'].items():
        if m['rc'] == 0:
            map_labelled(h, m, run['encrypted'])
    run['lost_phase'] = os.path.exists(os.path.join(dirn, 'lost-phase.txt'))
    run['catchup'] = read_catchup(dirn)
    run['store'] = read_store(dirn)
    bl = os.path.join(dirn, 'backlog.txt')
    if not os.path.exists(bl):
        raise RigError("no backlog.txt: the window's opening after the catch-up is not recorded")
    run['aged_group'], run['backlog'] = None, []
    for ln in read_lines(bl):
        w = ln.split('\t')
        if w[0] == 'aged_group' and len(w) == 2 and w[1].isdigit():
            run['aged_group'] = int(w[1])
        elif w[0] == 'backlog' and len(w) == 2:
            run['backlog'].append(w[1])
        else:
            raise RigError(f'a backlog.txt line the judge cannot read: {ln[:120]}')
    if run['aged_group'] is None:
        raise RigError("backlog.txt names no aged_group")
    run['info'] = [ln.split('\t') for ln in read_lines(os.path.join(dirn, 'info.tsv'))]
    return run


def judge(run):
    """-> (rows, cuts rows, exit code). Rows: (name, verdict, value, detail)."""
    rows = []

    def pin(name, ok_detail):
        ok, detail = ok_detail
        rows.append((name, 'PASS' if ok else 'FAIL', '', detail))
        return ok

    def control(name, caught, detail):
        rows.append((name, 'CAUGHT' if caught else 'MISSED', '', detail))

    window = window_of(run)
    run['window_set'] = set(window)
    for h in window:
        if h not in run['maps']:
            raise RigError(f'no map of window commit {h[:16]}')
        if run['maps'][h]['rc'] == 0 and h not in run['facts']:
            raise RigError(f'no facts of window commit {h[:16]}')
        if run['maps'][h]['rc'] == 3:
            raise RigError(f'map found no commit {h[:16]}: GC (none runs on main), or a wrong hash')
    cls = classify(run)
    run['cls'] = cls
    publish = [s for s, c in cls.items() if c['kind'] == 'publish']
    if publish:
        raise RigError(f'{len(publish)} publish PUTs of the refs key, and no agent runs')
    swaps = swaps_of(run, cls)
    seg_after_commit(run, window)
    per, beside = attribute(run, cls, swaps, window)
    named = segments_named(run, window)
    cuts = {h: u_of(run, per[h], named) for h in window}
    charged = [r for h in window for r in per[h]]
    maps_ok = all(run['maps'][h]['rc'] == 0 for h in window)

    pin('u_segments_match', pin_segments(run, window) if maps_ok else (False, 'a map failed'))
    pin('u_listing_match', pin_listing(run))
    pin('u_total_match', pin_total(run))
    pin('map_rules_agree', pin_map_agree(run, window))
    pin('map_within_segments', pin_map_within(run, window) if maps_ok else (False, 'a map failed'))
    have_facts = all(h in run['facts'] for h in window)
    pin('l_within_map', pin_l_within(run, window) if have_facts else (False, 'a commit has no facts'))
    pin('u_one_swap_per_commit', pin_one_swap(run, cls, swaps, window, charged))
    pin('l_offsets_verified', pin_offsets(run, window) if have_facts else (False, 'a commit has no facts'))
    pin('refs_chain', pin_refs_chain(run))
    l_list = [h for h in window if h in run['facts']]
    pin('window_same_cuts', pin_same_cuts(run, window, swaps, l_list))
    pin('l_from_bucket', pin_from_bucket(run, window) if have_facts else (False, 'a commit has no facts'))
    pin('zdb_leak_check', pin_zdb(run, window) if have_facts else (False, 'a commit has no facts'))
    ok, detail, seen = pin_lost(run, cls, swaps, window)
    pin('u_lost_attributed', (ok, detail))
    pin('window_after_catchup', pin_after_catchup(run, window))
    pin('window_clear_of_catchup', pin_clear_of_catchup(run))
    pin('store_room', pin_store_room(run, swaps, window))
    v, detail = pin_catchup(run['catchup'])
    rows.append(('catchup_bound_hit', v if v != 'HIT' else 'FAIL', '', detail))

    # ---- the controls, on altered copies of the run's own files
    alt = copy.deepcopy(run)
    seg_lines = [r for r in alt['puts'] if r['method'] == 'PUT' and r['outcome'] == 'ok'
                 and kind_of(r['key'], alt['prefix'], alt['refs_key']) == 'segment'
                 and r['key'].rsplit('/', 1)[-1] in named]
    if len(seg_lines) < 2:
        raise RigError('the window holds fewer than two segment PUTs: ctl_miscount has nothing to alter')
    gone = seg_lines[0]
    alt['puts'] = [r for r in alt['puts'] if r is not gone and not (r['key'] == gone['key'] and r['method'] == 'PUT')]
    seg_lines[-1]['received'] += 4096
    seg_lines[-1]['offered'] += 4096
    a1, _ = pin_segments(alt, window)
    a2, _ = pin_listing(alt)
    control('ctl_miscount', not a1 and not a2,
            f'u_segments_match {"FAIL" if not a1 else "PASS"}, u_listing_match {"FAIL" if not a2 else "PASS"}')

    alt_maps = copy.deepcopy(run['maps'])
    chain = [run['c0']] + window
    for prev, cur in zip(chain, chain[1:]):
        if prev in run['maps'] and run['maps'][prev]['rc'] == 0:
            alt_maps[cur]['runs'] = run['maps'][cur]['runs'] + run['maps'][prev]['runs']
    ok, _ = pin_map_within(run, window, alt_maps)
    control('ctl_oldmap', not ok, 'Map(N) with Map(N-1) added: map_within_segments ' + ('PASS' if ok else 'FAIL'))

    if have_facts:
        ok, _ = pin_l_within(run, window, {h: run['facts'][h]['alloc'] for h in window})
        control('ctl_whole', not ok, 'L(N) taken as alloc(N): l_within_map ' + ('PASS' if ok else 'FAIL'))
    else:
        control('ctl_whole', False, 'not run: a commit has no facts')

    ok, _ = pin_same_cuts(run, window, swaps, l_list[1:] + l_list[:1])
    control('ctl_shift', not ok, "L's commits shifted by one: window_same_cuts " + ('PASS' if ok else 'FAIL'))

    renewals = [r for r in refs_puts(run) if swaps.get(run['c0'], 0) < r['seq'] <= swaps.get(window[-1], 0)
                and cls[r['seq']]['kind'] == 'lease']
    if not renewals:
        raise RigError('no lease renewal inside the window: ctl_renewal_in_cut cannot be judged')
    per2, _ = attribute(run, cls, swaps, window, exclude=('publish',))
    ok, _ = pin_one_swap(run, cls, swaps, window, [r for h in window for r in per2[h]])
    control('ctl_renewal_in_cut', not ok,
            f'{len(renewals)} renewals charged to their cuts: u_one_swap_per_commit ' + ('PASS' if ok else 'FAIL'))

    wrong = first_refs_after_commit(run)
    applies = [h for h in window if wrong.get(h) is not None and wrong[h] != swaps.get(h)]
    if applies:
        ok, _ = pin_one_swap(run, cls, {**swaps, **{h: wrong[h] for h in applies}}, window, charged)
        control('ctl_first_refs_swap', not ok, f'a renewal fell between commit/<N> and its swap at {len(applies)} '
                'commits: u_one_swap_per_commit ' + ('PASS' if ok else 'FAIL'))
    else:
        rows.append(('ctl_first_refs_swap', 'NOT APPLICABLE', '',
                     'no renewal fell between a commit PUT and its swap in this run (the fixtures judge it)'))

    lo, hi = swaps.get(run['c0'], 0), swaps.get(window[-1], 0)
    reverse = [r for r in refs_puts(run) if r['outcome'] != 'ok' and lo < r['seq'] <= hi
               and cls[r['seq']]['kind'] == 'lease' and cls[r['seq']]['base_seq'] != prev_ok(run, r['seq'])]
    if reverse:
        cls_seq = classify(run, base_rule='seq')
        per3, _ = attribute(run, cls_seq, swaps, window)
        ok, _ = pin_one_swap(run, cls_seq, swaps, window, [r for h in window for r in per3[h]])
        control('ctl_seq_base', not ok, f'{len(reverse)} renewals refused after a swap won, classified against the '
                'last ok body in seq order: u_one_swap_per_commit ' + ('PASS' if ok else 'FAIL'))
    else:
        rows.append(('ctl_seq_base', 'NOT APPLICABLE', '',
                     'no renewal was refused after a swap won in this run (the fixtures judge it)'))

    if seen:
        control('ctl_lost_figure', *lost_figure_control(run, cls, swaps, window, seen))
    else:
        rows.append(('ctl_lost_figure', 'NOT APPLICABLE', '', "u_lost_attributed fails on the run's own figure"))

    if have_facts:
        ver = [h for h in window if run['facts'][h]['verified']]
        caught = bool(ver) and all(run['facts'][h]['ctl_offset']['bad'] > 0 for h in ver)
        control('ctl_offset', caught, f'DVA_OFFSET taken as 0 on {len(ver)} verified commits: the checksum clause '
                + ('fails' if caught else 'passes on one'))
        caught = all(run['facts'][h]['ctl_logvdev_caught'] for h in window)
        control('ctl_logvdev', caught, 'the vdev filter off, log-vdev DVAs in the list: the vdev clause '
                + ('fails' if caught else 'passes on one'))
    else:
        control('ctl_offset', False, 'not run: a commit has no facts')
        control('ctl_logvdev', False, 'not run: a commit has no facts')

    # ---- the figures
    su = {k: sum(cuts[h]['u'][k] for h in window) for k in KINDS}
    U = sum(su.values())

    def dead_in(m):
        room = seg_plain(m)
        return (m['seg_bytes'] if room is None else room) - m['map_data']
    lost = sum(cuts[h]['lost'] for h in window)
    orphan = sum(cuts[h]['orphan'] for h in window)
    L = sum(run['facts'][h]['l'] for h in window) if have_facts else 0
    alloc = sum(run['facts'][h]['alloc'] for h in window) if have_facts else 0
    info = [('u_total', U, 'offered bytes of every PUT charged to the window')]
    info += [(f'u_{k}', su[k], '') for k in KINDS]
    info += [('u_lost', lost, 'PUTs not ok, unclassifiable refs bodies and orphan commit objects'),
             ('u_orphan', orphan, 'ok segment PUTs no window commit names'),
             ('orphan_commits', sum(cuts[h]['orphan_commits'] for h in window), 'commit objects of a lost swap'),
             ('refs_unclassifiable', f"{sum(cuts[h]['unclass'][0] for h in window)} "
              f"{sum(cuts[h]['unclass'][1] for h in window)}", 'count, bytes (in U as lost: an upper bound)'),
             ('lost_swaps_refused', f"{len(seen['swaps'])} {sum(r['offered'] for r in seen['swaps'])}" if seen
              else 'n/a', 'count, bytes: swaps refused 412 behind a lease renewal in the cuts of the ctl_lost phase '
              '(outside the window, not in U)'),
             ('u_dead_in_commit', sum(dead_in(run['maps'][h]) for h in window),
              "segment bytes of the window's commits that their maps do not reach"),
             ('u_received_total', sum(r['received'] for h in window for r in per[h]), ''),
             ('u_wire_total', sum(r['wire'] for h in window for r in per[h]), ''),
             ('not_a_cut_lease', sum(r['offered'] for r in beside if cls[r['seq']]['kind'] == 'lease'),
              'lease renewals inside the window, beside U'),
             ('not_a_cut_publish', sum(r['offered'] for r in beside if cls[r['seq']]['kind'] == 'publish'), ''),
             ('l_total', L, ''), ('map_total', sum(run['facts'][h]['map'] for h in window) if have_facts else 0, ''),
             ('alloc_mean', alloc // max(1, len(window)), ''),
             ('label_total', sum(run['facts'][h]['label'] for h in window) if have_facts else 0,
              'map bytes in the labels and boot block: in U, never in L'),
             ('ganged_max', max((run['facts'][h]['ganged'] for h in window), default=0) if have_facts else 0, ''),
             ('zdb_leak_logvdev', sum(run['facts'][h]['leaks_log'] for h in window) if have_facts else 0,
              "leaks zdb reports only on the stand-in log device: the rig's matter"),
             ('window_k', len(window), f'c1 {window[0][:16]} .. cK {window[-1][:16]}'),
             ('refs_unclassified_outside',
              sum(1 for s, c in cls.items() if c['kind'] == 'unclassified'
                  and not swaps[run['c0']] < s <= swaps[window[-1]]),
              'refs PUTs outside the window that no class fits (the create, a start): not judged')]
    so, sc = run['status_open'], run['status_close']
    for key in ('cuts', 'cuts_replaced', 'cuts_abandoned', 'uploaded', 'upload_cuts_lost'):
        if key in so and key in sc and so[key].isdigit() and sc[key].isdigit():
            info.append((f'window_{key}', int(sc[key]) - int(so[key]), 'between the status reads at the window'))
    for name, value, note in info:
        rows.append((name, 'INFO', value, note))

    def ratio(name, num, den, note):
        if den <= 0:
            rows.append((name, 'INFO', 'n/a', f'{note}; the denominator is 0'))
            return
        v = num / den
        verdict = 'INFO' if RATIO_LIMIT is None or name != 'ratio_window' else ('PASS' if v <= RATIO_LIMIT else 'FAIL')
        rows.append((name, verdict, f'{v:.3f}', f'{note} over K={len(window)} commits'))
    ratio('ratio_window', U, L, 'ΣU / ΣL')
    if run['encrypted']:
        crypto = sum(crypto_bytes(r['key'], run['prefix'], r['offered']) for h in window for r in per[h])
        rows.append(('u_crypto', 'INFO', crypto, 'the tags and envelopes within u_total: ratio_window counts them'))
        ratio('ratio_window_plain', U - crypto, L, '(ΣU - the encryption\'s bytes) / ΣL, beside ratio_window: not the '
              'criterion')
    ratio('ratio_no_lost', U - lost - orphan, L, '(ΣU - lost - orphan) / ΣL')
    ratio('ratio_alloc', U, alloc, 'ΣU / Σalloc, the trivial ratio, not the criterion')
    rows.extend(first_cut_rows(run, window, cuts))
    rows.extend(tail_rows(run, cls, swaps))
    rows.extend(backlog_rows(run, cls, swaps))
    rows.append(seed_row(run, cls, swaps, window))
    for x in run['info']:
        rows.append((x[0], 'INFO', x[1] if len(x) > 1 else '', x[2] if len(x) > 2 else ''))

    cut_rows = []
    for h in window:
        f = run['facts'].get(h, {})
        lease = sum(r['offered'] for r in beside if cls[r['seq']]['kind'] == 'lease'
                    and swaps[chain[chain.index(h) - 1]] < r['seq'] <= swaps[h])
        p = run['commits'].get(h)
        grp = next((c[2] for c in run['log'] if c[0] == h), '')
        cut_rows.append([h, p or 'none', grp] + [cuts[h]['u'][k] for k in KINDS]
                        + [cuts[h]['lost'], cuts[h]['orphan'], lease, f.get('map', ''), f.get('l', ''),
                           f.get('alloc', ''), f.get('label', ''), f.get('ganged', '')])
    bad = any(v in ('FAIL', 'MISSED') for _, v, _, _ in rows)
    return rows, cut_rows, 1 if bad else 0


def seed_row(run, cls, swaps, window):
    """ratio_seed: U / L of the first commit of a new cut state on the aged image (plan §7, Q-3), from
    seed.txt (`seed HEX`, or `none REASON`). A PUT refused 507 after cK's swap: NOT MEASURED (store full)."""
    late = refused_507(run, lo=swaps.get(window[-1], 0))
    if late:
        return ('ratio_seed', 'NOT MEASURED', '', f"store full: {len(late)} PUTs after cK's swap refused 507 "
                f"(the first seq {late[0]['seq']})")
    w = (read_text(os.path.join(run['dir'], 'seed.txt'), '') or '').split(None, 1)
    if not w:
        return ('ratio_seed', 'NOT MEASURED', '', 'the recording ran no seed phase')
    if w[0] != 'seed':
        return ('ratio_seed', 'NOT MEASURED', '', (w[1] if len(w) > 1 else '').strip())
    h = w[1].strip()
    if h not in swaps or h not in run['facts']:
        return ('ratio_seed', 'NOT MEASURED', '', f'the seed {h[:16]} has no swap or no facts')
    lo = max((s for s in swaps.values() if s < swaps[h]), default=0)
    puts = [r for r in run['puts'] if r['method'] == 'PUT' and lo < r['seq'] <= swaps[h]
            and not (r['key'] == run['refs_key'] and cls[r['seq']]['kind'] in ('lease', 'publish'))]
    u, lv = sum(r['offered'] for r in puts), run['facts'][h]['l']
    if lv <= 0:
        return ('ratio_seed', 'NOT MEASURED', '', f'the seed {h[:16]} has L 0 (U {u})')
    return ('ratio_seed', 'INFO', f'{u / lv:.3f}', f'U {u} / L {lv} of the seed {h[:16]}, the first commit of a '
            'new cut state on the aged image')


CUT_COLS = ['commit', 'parent', 'group'] + [f'u_{k}' for k in KINDS] + ['u_lost', 'u_orphan', 'lease', 'map', 'l',
                                                                        'alloc', 'label', 'ganged']


def load_hit(dirn):
    """What a run whose window never opened leaves: the PUT log, the refs key, catchup.txt, the status
    at the bound, the proxy's notes."""
    puts, total = read_put_log(os.path.join(dirn, 'put-log.tsv'))
    refs_key = (read_text(os.path.join(dirn, 'refs-key.txt'), '') or '').strip()
    if not refs_key.endswith('/refs'):
        raise RigError(f'refs-key.txt names {refs_key!r}, not a refs key')
    run = {'dir': dirn, 'puts': puts, 'total': total, 'refs_key': refs_key, 'prefix': refs_key[:-len('refs')],
           'catchup': read_catchup(dirn),
           'status_close': parse_status(read_text(os.path.join(dirn, 'status-close.txt'), '')),
           'notes': read_lines(os.path.join(dirn, 'put-count.log')),
           'info': [ln.split('\t') for ln in read_lines(os.path.join(dirn, 'info.tsv'))]}
    return run


def uploader_at(st, notes, at, prefix, refs_key, when):
    """The uploader's and the proxy's figures at a stop (the bound, a full store) -> (missing counters,
    upload_errors, refused PUTs by status, proxy notes, text)."""
    seg = [r for r in at if r['method'] == 'PUT' and kind_of(r['key'], prefix, refs_key) == 'segment']
    by, refused = {}, {}
    for r in seg:
        by[r['outcome']] = by.get(r['outcome'], 0) + 1
    for r in at:
        if r['method'] == 'PUT' and r['outcome'] == 'refused':
            refused[r['status']] = refused.get(r['status'], 0) + 1
    missing = [k for k in HIT_COUNTERS if not st.get(k, '').isdigit()]
    errors = int(st['upload_errors']) if 'upload_errors' not in missing else 0
    text = (f"upload_state {st.get('upload_state', '?')}, upload_errors {st.get('upload_errors', '?')}, "
            f"upload_last_error '{st.get('upload_last_error', 'none')}'; "
            f"{len(seg)} segment PUTs, {sum(r['offered'] for r in seg)} bytes offered: "
            f"{', '.join(f'{k} {v}' for k, v in sorted(by.items())) or 'none'}; refused PUTs by status: "
            f"{', '.join(f'{k} x{v}' for k, v in sorted(refused.items())) or 'none'}; "
            f"uploaded {st.get('uploaded', '?')}, cuts {st.get('cuts', '?')}, "
            f"cuts_replaced {st.get('cuts_replaced', '?')}, cuts_abandoned {st.get('cuts_abandoned', '?')} "
            f"({when}); proxy faults {len(notes)}" + (f" (the first: {notes[0][:120]})" if notes else ''))
    return missing, errors, refused, text


def bound_cause(c, st, notes, puts, prefix, refs_key):
    """The catch-up bound's reading -> (cause, text): cause '' when the bound is the only cause, else
    'upload errors', 'proxy faults' or 'counters missing'. The text names the bound, head's group and G,
    upload_state, upload_errors, the uploader's last error and the refused PUTs by status, with the counts
    (the same words in the summary, rig-error.txt and the NOT MEASURED line)."""
    at = first_lines(puts, c['put_lines'])
    notes = notes[:c['proxy_notes']]
    missing, errors, _, text = uploader_at(st, notes, at, prefix, refs_key, 'at the bound')
    cause = ('counters missing: ' + ', '.join(missing) if missing else 'upload errors' if errors > 0
             else 'proxy faults' if notes or any(r['outcome'] == 'unsupported' for r in at) else '')
    figures = (f"head group {c['head_group']} vs G {c['aged_group']} after {c['seconds']} s (limit {c['limit']} s); "
               + text)
    return cause, 'catch-up bound hit' + (f', with {cause}' if cause else '') + ': ' + figures


def lost_words(st):
    v = st.get('lost_cut_bytes', '')
    return f'lost_cut_bytes {v}' if v.isdigit() else 'lost_cut_bytes not in the status'


def store_cause(run):
    """A full store's reading (load_store's run) -> (cause, text, races), as bound_cause: cause '' when the
    store is the only cause. Upload errors belong to it only when each has its PUT refused 507: no more errors
    than such PUTs in the log as read now (the status at the stop is read before, so the log holds every 507
    it counted). Refs PUTs refused 412 behind the uploader's own other writer (races: refused_races) are no
    cause: the retry is in the log. Any other refused status, errors beyond the 507s (with no 507, every
    error), a proxy fault or a missing counter are (docs/skyzfs-m4-t0c-plan.md §2; the review of #310)."""
    s, st = run['store'], run['status_close']
    at = first_lines(run['puts'], s['put_lines'])
    notes = run['notes'][:s['proxy_notes']]
    missing, errors, _, text = uploader_at(st, notes, at, run['prefix'], run['refs_key'], 'at the stop')
    n507 = len(refused_507(run))
    refused = [r for r in at if r['method'] == 'PUT' and r['outcome'] == 'refused' and r['status'] != '507']
    races, rest = refused_races(run, [r for r in refused if r['status'] == '412'])
    other = sorted({r['status'] for r in refused if all(r is not x for x in races)})
    cause = ('counters missing: ' + ', '.join(missing) if missing
             else 'refused PUTs other than 507: ' + ', '.join(other) if other
             else f'upload errors beyond the PUTs refused 507 ({errors} > {n507})' if errors > n507
             else 'proxy faults' if notes or any(r['outcome'] == 'unsupported' for r in at) else '')
    return cause, ('store full' + (f', with {cause}' if cause else '') + ': ' + store_words(s) + '; ' + text
                   + '; ' + races_said(races) + ''.join(f"; seq {r['seq']}: {why}" for r, why in rest[:3])
                   + '; ' + lost_words(st)), races


def races_said(races):
    return (f"refs PUTs refused 412 behind the uploader's own other write, written again ok: {len(races)}, "
            f"{sum(r['offered'] for r in races)} bytes")


def load_bound(dirn):
    """What the recording has at the moment of the bound, the proxy still running."""
    c = read_catchup(dirn)
    puts, _ = read_put_log(os.path.join(dirn, 'put-log.tsv'), limit=c['put_lines'])
    refs_key = (read_text(os.path.join(dirn, 'refs-key.txt'), '') or '').strip()
    if not refs_key.endswith('/refs'):
        raise RigError(f'refs-key.txt names {refs_key!r}, not a refs key')
    return {'catchup': c, 'puts': puts, 'refs_key': refs_key, 'prefix': refs_key[:-len('refs')],
            'status_close': parse_status(read_text(os.path.join(dirn, 'status-close.txt'), '')),
            'notes': read_lines(os.path.join(dirn, 'put-count.log'))}


def judge_hit(run):
    """The catch-up bound was hit: the window never opened. NOT MEASURED, exit 0, only when the bound is the
    cause and every pin that can be read passes; an uploader error, a proxy fault or a missing counter is the
    rig's error (the lead's ruling on #303)."""
    c, st = run['catchup'], run['status_close']
    unsup = [r for r in run['puts'] if r['outcome'] == 'unsupported']
    if unsup:
        raise RigError(f"the proxy could not carry {len(unsup)} requests (502 unsupported)")
    cause, text = bound_cause(c, st, run['notes'], run['puts'], run['prefix'], run['refs_key'])
    if cause:
        raise RigError(text)
    seg = [r for r in first_lines(run['puts'], c['put_lines']) if r['method'] == 'PUT'
           and kind_of(r['key'], run['prefix'], run['refs_key']) == 'segment']
    by = {}
    for r in seg:
        by[r['outcome']] = by.get(r['outcome'], 0) + 1
    outcomes = ', '.join(f'{k} {v}' for k, v in sorted(by.items())) or 'none'
    figures = text.split(': ', 1)[1]
    rows = []
    v, detail = pin_catchup(c)
    rows.append(('catchup_bound_hit', v, '', detail))
    ok, d = pin_total(run)
    rows.append(('u_total_match', 'PASS' if ok else 'FAIL', '', d))
    ok, d = pin_refs_chain(run)
    rows.append(('refs_chain', 'PASS' if ok else 'FAIL', '', d))
    why = f"uploader did not catch up within {c['limit'] // 60} min: {figures}"
    rows.append(('ratio_window', 'NOT MEASURED', '', why))
    for name in ('u_segments_match', 'u_listing_match', 'map_rules_agree', 'map_within_segments', 'l_within_map',
                 'u_one_swap_per_commit', 'l_offsets_verified', 'window_same_cuts', 'l_from_bucket',
                 'zdb_leak_check', 'u_lost_attributed', 'window_after_catchup'):
        rows.append((name, 'NOT MEASURED', '', 'no window: the catch-up bound was hit'))
    rows.append(('segment_puts_at_bound', 'INFO', len(seg), outcomes))
    rows.append(('segment_bytes_at_bound', 'INFO', sum(r['offered'] for r in seg), 'offered'))
    for k in HIT_COUNTERS + ('upload_cuts_lost', 'upload_state'):
        if k in st:
            rows.append((f'bound_{k}', 'INFO', st[k], 'the status at the bound'))
    for x in run['info']:
        rows.append((x[0], 'INFO', x[1] if len(x) > 1 else '', x[2] if len(x) > 2 else ''))
    bad = any(v in ('FAIL', 'MISSED') for _, v, _, _ in rows)
    return rows, [], 1 if bad else 0


def load_store(dirn, at_stop=False):
    """What a run stopped by a full store before cK leaves: as load_hit, and store.txt. at_stop: the proxy
    still runs, so a half-written last line of the PUT log is left out; otherwise the log is whole and such a
    line is the rig's error. store_cause reads the PUTs up to store.txt's put_lines, the 507s in all, and
    what a refs PUT refused 412 lost to and its retry in all."""
    s = read_store(dirn)
    path = os.path.join(dirn, 'put-log.tsv')
    try:
        puts, total = read_put_log(path)
    except RigError:
        if not at_stop:
            raise
        # The proxy still runs: its last line may be half written.
        puts, total = read_put_log(path, limit=max(len(read_lines(path)) - 1, s['put_lines']))
    refs_key = (read_text(os.path.join(dirn, 'refs-key.txt'), '') or '').strip()
    if not refs_key.endswith('/refs'):
        raise RigError(f'refs-key.txt names {refs_key!r}, not a refs key')
    run = {'dir': dirn, 'puts': puts, 'total': total, 'refs_key': refs_key, 'prefix': refs_key[:-len('refs')],
           'catchup': read_catchup(dirn), 'store': s,
           'status_close': parse_status(read_text(os.path.join(dirn, 'status-close.txt'), '')),
           'notes': read_lines(os.path.join(dirn, 'put-count.log')),
           'info': [ln.split('\t') for ln in read_lines(os.path.join(dirn, 'info.tsv'))]
           if os.path.exists(os.path.join(dirn, 'info.tsv')) else []}
    read_bodies(run, dirn, whole=False)
    return run


def judge_store(run):
    """The store filled before cK: NOT MEASURED (store full), exit 0, only when it is the cause and every pin
    that can be read passes; any other cause is the rig's error (docs/skyzfs-m4-t0c-plan.md §2)."""
    s, st = run['store'], run['status_close']
    if not full_before_ck(s):
        raise RigError(f"store.txt records no full store before cK ({s['state']} in the {s['phase']})")
    unsup = [r for r in run['puts'] if r['outcome'] == 'unsupported']
    if unsup:
        raise RigError(f"the proxy could not carry {len(unsup)} requests (502 unsupported)")
    cause, text, races = store_cause(run)
    if cause:
        raise RigError(text)
    figures = text.split(': ', 1)[1]
    rows = [('store_room', 'NOT MEASURED', '', f'store full: {figures}')]
    v, detail = pin_catchup(run['catchup'])
    rows.append(('catchup_bound_hit', v, '', detail))
    ok, d = pin_total(run)
    rows.append(('u_total_match', 'PASS' if ok else 'FAIL', '', d))
    ok, d = pin_refs_chain(run)
    rows.append(('refs_chain', 'PASS' if ok else 'FAIL', '', d))
    rows.append(('ratio_window', 'NOT MEASURED', '', f'store full: {figures}'))
    for name in ('u_segments_match', 'u_listing_match', 'map_rules_agree', 'map_within_segments', 'l_within_map',
                 'u_one_swap_per_commit', 'l_offsets_verified', 'window_same_cuts', 'l_from_bucket',
                 'zdb_leak_check', 'u_lost_attributed', 'window_after_catchup', 'window_clear_of_catchup'):
        rows.append((name, 'NOT MEASURED', '', 'no window read: the store filled before cK'))
    for k in ('fs_free', 'reserve', 'floor', 'bucket', 'cap', 'limit', 'n507'):
        rows.append((f'store_{k}', 'INFO', s[k], 'at the stop'))
    rows.append(('stop_refs_races', 'INFO', f"{len(races)} {sum(r['offered'] for r in races)}",
                 "count, bytes: refs PUTs refused 412 behind the uploader's own other write, up to the stop"))
    for k in HIT_COUNTERS + ('upload_cuts_lost', 'upload_state', 'lost_cut_bytes'):
        if k in st:
            rows.append((f'stop_{k}', 'INFO', st[k], 'the status at the stop'))
    for x in run['info']:
        rows.append((x[0], 'INFO', x[1] if len(x) > 1 else '', x[2] if len(x) > 2 else ''))
    bad = any(v in ('FAIL', 'MISSED') for _, v, _, _ in rows)
    return rows, [], 1 if bad else 0


ATTEMPT_DIR = re.compile(r'^eff-rig-(.+)-autotrim-(on|off)$')
# Rows that give no baseline number this round, whatever their windows show (docs/skyzfs-m4-t0c-plan.md §4
# item 4 and §5). The lead lifts it for the next fixed-count round, in which all four rows count under one rule.
NOT_BASELINE = {('ubuntu-26.04-arm', 'on')}


def attempt_of(dirn):
    """One record job's artifact -> (outcome, ratio_window, tail_ratio, c1, lost_cut_bytes), '-' where none
    (docs/skyzfs-m4-t0c-plan.md §5)."""
    first = (read_text(os.path.join(dirn, 'summary.md'), '') or '').split('\n', 1)[0]
    rows = {}
    if os.path.exists(os.path.join(dirn, 'results.tsv')):
        rows = {w[0]: w for w in (ln.split('\t') for ln in read_lines(os.path.join(dirn, 'results.tsv')))}
    st = parse_status(read_text(os.path.join(dirn, 'status-close.txt'), '') or '')
    lost = st.get('lost_cut_bytes', '-') if st.get('lost_cut_bytes', '').isdigit() else '-'
    m = re.match(r'^Exit (\d+): (.*)$', first)
    if not m or m.group(1) == '2':
        return 'rig error', '-', '-', '-', lost
    if m.group(1) == '1':
        return 'verdict', '-', '-', '-', lost
    if m.group(1) != '0':
        raise RigError(f'{dirn}: a summary the judge cannot read: {first[:120]}')
    rw = rows.get('ratio_window', [])
    if len(rw) > 2 and rw[1] == 'INFO':
        tail = rows.get('tail_ratio', ['', '', '-'])[2] or '-'
        c1 = re.match(r'^c1 ([0-9.]+)', rows.get('window_first_cuts', ['', '', ''])[2])
        return 'opened', rw[2], tail, c1.group(1) if c1 else '-', lost
    if m.group(2).startswith('NOT MEASURED (store full)'):
        return 'catch-up failed (store full)', '-', '-', '-', lost
    if m.group(2).startswith('NOT MEASURED (uploader did not catch up'):
        return 'catch-up failed (bound)', '-', '-', '-', lost
    raise RigError(f'{dirn}: exit 0 with no window and no known cause: {first[:120]}')


def attempts(root):
    """ROOT/RUN/eff-rig-IMAGE-autotrim-X/ -> (attempt lines, row lines, exit code). A row counts every attempt
    but a rig error; its rate is opened / counted, its ratio the median ratio_window of its opened windows."""
    att, have = [], {}
    for run in sorted(os.listdir(root)):
        rd = os.path.join(root, run)
        if not os.path.isdir(rd):
            continue
        have[run] = set()
        for name in sorted(os.listdir(rd)):
            m = ATTEMPT_DIR.match(name)
            if m and os.path.isdir(os.path.join(rd, name)):
                have[run].add((m.group(1), m.group(2)))
                att.append((m.group(1), m.group(2), run) + attempt_of(os.path.join(rd, name)))
    # Every dispatch runs every row: a job that left no artifact is an attempt the table would drop.
    every = set().union(*have.values()) if have else set()
    if not every:
        raise RigError(f'{root} holds no attempt')
    for run, rows in sorted(have.items()):
        for image, autotrim in sorted(every - rows):
            raise RigError(f'run {run} has no artifact for {image} autotrim {autotrim}: a missing attempt is '
                           'not dropped')
    by = {}
    for a in att:
        by.setdefault((a[0], a[1]), []).append(a)
    rows = []
    for (image, autotrim), xs in sorted(by.items()):
        counted = [a for a in xs if a[3] != 'rig error']
        ratios = [float(a[4]) for a in counted if a[3] == 'opened']
        med = f'{statistics.median(ratios):.3f}' if ratios else 'NOT MEASURED'
        rate = f'{len(ratios)}/{len(counted)}'
        if (image, autotrim) in NOT_BASELINE:
            seen = f'observed, not a baseline: {rate} windows' + (f', {med}' if ratios else '')
            rows.append(('row', image, autotrim, len(counted), len(ratios), rate, 'not a baseline row (§4 item 4)',
                         '-', seen))
        else:
            rows.append(('row', image, autotrim, len(counted), len(ratios), rate, med, len(ratios), '-'))
    code = 1 if any(a[3] == 'verdict' for a in att) else 0
    return [('attempt',) + a for a in att], rows, code


def write_out(dirn, rows, cut_rows, code, why='', head0=None):
    with open(os.path.join(dirn, 'results.tsv'), 'w') as f:
        for r in rows:
            f.write('\t'.join(str(x) for x in r) + '\n')
    with open(os.path.join(dirn, 'cuts.tsv'), 'w') as f:
        f.write('\t'.join(CUT_COLS) + '\n')
        for r in cut_rows:
            f.write('\t'.join(str(x) for x in r) + '\n')
    head = {0: head0 or 'every pin PASS, every control CAUGHT; the ratios are INFO (the baseline)',
            1: 'a verdict: a pin FAIL or a control MISSED', 2: f"the rig's own error, not a verdict: {why}"}[code]
    with open(os.path.join(dirn, 'summary.md'), 'w') as f:
        f.write(f'Exit {code}: {head}.\n\n')
        if rows:
            f.write('| line | verdict | value | detail |\n|---|---|---|---|\n')
            for r in rows:
                f.write('| ' + ' | '.join(str(x).replace('|', '/') for x in r) + ' |\n')


def main(argv):
    if len(argv) >= 4 and argv[0] == 'commit':
        try:
            facts = commit_facts(argv[1], argv[2], argv[3], '--verify' in argv[4:])
        except RigError as e:
            print(f'eff_check: rig error: {e}', file=sys.stderr)
            return 2
        os.makedirs(os.path.join(argv[1], 'facts'), exist_ok=True)
        with open(os.path.join(argv[1], 'facts', f'{argv[2]}.json'), 'w') as f:
            json.dump(facts, f, indent=1, default=str)
        print(f"facts {argv[2]} l {facts['l']} map {facts['map']} alloc {facts['alloc']}")
        return 0
    if len(argv) == 2 and argv[0] == 'judge':
        head0 = None
        try:
            state = read_catchup(argv[1])['state']
            if state == 'bound_hit':
                rows, cut_rows, code = judge_hit(load_hit(argv[1]))
                head0 = ('NOT MEASURED (uploader did not catch up within 30 min): the catch-up bound was hit, '
                         'its cause is the bound alone, and every pin that can be read PASS')
            elif state == 'store_full' or full_before_ck(read_store(argv[1])):
                run = load_store(argv[1])
                rows, cut_rows, code = judge_store(run)
                head0 = ('NOT MEASURED (store full): the store filled before cK, its cause is the store alone, '
                         f"and every pin that can be read PASS; {lost_words(run['status_close'])}")
            else:
                rows, cut_rows, code = judge(load(argv[1]))
        except RigError as e:
            print(f'eff_check: rig error: {e}', file=sys.stderr)
            write_out(argv[1], [('rig_error', 'ERROR', '', str(e))], [], 2, str(e))
            return 2
        write_out(argv[1], rows, cut_rows, code, head0=head0)
        for r in rows:
            print('\t'.join(str(x) for x in r))
        return code
    if len(argv) == 2 and argv[0] == 'bound':
        # At the catch-up bound, before anything is stopped: 0 when the bound is the only cause (the
        # recording goes on to stop the daemon and judge), else 2 at once with the cause in the summary.
        try:
            run = load_bound(argv[1])
            cause, text = bound_cause(run['catchup'], run['status_close'], run['notes'], run['puts'],
                                      run['prefix'], run['refs_key'])
        except RigError as e:
            print(f'eff_check: rig error: {e}', file=sys.stderr)
            write_out(argv[1], [('rig_error', 'ERROR', '', str(e))], [], 2, str(e))
            return 2
        print(text)
        if cause:
            v, detail = pin_catchup(run['catchup'])
            write_out(argv[1], [('catchup_bound_hit', v, '', detail), ('rig_error', 'ERROR', '', text)], [], 2, text)
            return 2
        return 0
    if len(argv) == 2 and argv[0] == 'store':
        # At a full store before cK, before anything is stopped: as `bound`.
        try:
            run = load_store(argv[1], at_stop=True)
            cause, text, _ = store_cause(run)
        except RigError as e:
            print(f'eff_check: rig error: {e}', file=sys.stderr)
            write_out(argv[1], [('rig_error', 'ERROR', '', str(e))], [], 2, str(e))
            return 2
        print(text)
        if cause:
            write_out(argv[1], [('store_room', 'NOT MEASURED', '', text), ('rig_error', 'ERROR', '', text)], [], 2,
                      text)
            return 2
        return 0
    if len(argv) == 2 and argv[0] == 'attempts':
        try:
            att, rows, code = attempts(argv[1])
        except Exception as e:      # a crash is the rig's error, never exit 1 (a verdict)
            print(f'eff_check: rig error: {type(e).__name__}: {e}', file=sys.stderr)
            return 2
        for r in att + rows:
            print('\t'.join(str(x) for x in r))
        return code
    if len(argv) == 2 and argv[0] == 'window':
        try:
            run = {'log': parse_log(read_lines(os.path.join(argv[1], 'log.tsv'))),
                   'c0': (read_text(os.path.join(argv[1], 'c0.txt'), '') or '').strip(),
                   'k': int((read_text(os.path.join(argv[1], 'k.txt'), '0') or '0').strip())}
            print('\n'.join([run['c0']] + window_of(run)))
        except RigError as e:
            print(f'eff_check: rig error: {e}', file=sys.stderr)
            return 2
        return 0
    if len(argv) >= 2 and argv[0] == 'listing':
        pages = []
        for p in argv[1:]:
            with open(p, 'rb') as f:
                pages.append(f.read())
        for k, s in listing_from_xml(pages):
            print(f'{k}\t{s}')
        return 0
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
