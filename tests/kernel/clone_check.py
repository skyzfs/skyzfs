#!/usr/bin/env python3
"""The clone courses' check (M3.2, design §5.4; the M3 notes' N2 list):
one course of tests/kernel/clone-record.sh, called by cache_check.py
(the cache rig's CUT_CHECK) for a clone course's name.

Usage: clone_check.py NAME DIR LOG BASE DEV_BYTES

What the course recorded is in DIR/k (clone-record.sh says each file).
The lines, each `KEY VERDICT DETAIL` in DIR/results.tsv. A clone is
held against the published snapshot ct of cut-NAME: its row's commit,
its manifest (the bytes the publish wrote), the source's id and size.

clplain:
- clone_made: the clone ended 0 and said it made the volume.
- shape_plain: node B finds the clone as a clone is made: a superblock of
  the source's size and shard size, a clone base that names the source
  and ct's commit, head one commit with no parent; the file `clone` names
  cut-NAME, ct, ct's commit, the manifest's length and hash as ct's row
  has them, and head's commit as its base; snap/ct is pinned by
  clone:NAME and by no other holder (clkill: by the course's clones made
  so far, exactly); --manifest-out holds the published manifest.
- labels_present: serve 1 of the clone, started with object storage
  down, came ready without saying it could not read the labels' rings:
  the four labels were on this node before its first start.
- ctl_labels_absent: a cache volume of the source's head (no labels
  held), started the same way, said so or did not come ready: CAUGHT,
  else FAILED (the line above could not tell the two).
- reads_source: ct's files read through the clone (each block a fetch
  but the labels) are the manifest's, name for name.
- first_upload: serve 1 at rest uploaded at least one cut, its last
  rule delta, no block as a hole's zeros, nothing held, idle. A whole
  cut is allowed: a clone serves as a cache volume, whose first cut of a
  state is whole but holds only the present blocks and goes up as a
  delta onto its base (lineage shows it did).
- lineage: node B's log of the clone at the end runs from head down to
  the clone's first commit (rig-first), through each parent, with at
  least one commit above it: the first upload was a delta onto the
  clone's first commit.
- base_is_head: serve 2 says as its base the commit head names.
- served_refused: the same clone command, run again once the clone had
  been served, ended 1 and made nothing in its directory.
- source_untouched: cut-NAME's head at the end is the seed's.
- base_content: clend holds every file of ct the clone did not write
  over, with ct's digest, and the file it wrote over with another.
- nodeb_head: node B imports the clone's head read-only and finds clend
  with its files; every copy of every block passes.
- ctl_first: node B on rig-first (the clone's first commit) must not
  find clend, while the pool imports whole: CAUGHT, else FAILED.

clkill:
- again_first, again_found: a clone made into one directory, removed
  unserved, and the same command run into another, which ended 0 and
  said it found the clone as a clone left it; shape_again and
  reads_again as above for it.
- With the daemon's `clone --kill-at`: kill_steps (the help's list
  after --kill-at is STEPS), and for each STEP: kill_STEP (the run ended
  137, and its stderr has the hook's own line for STEP, `skyzfsd: test
  hook --kill-at: killed at STEP`); left_STEP (what the kill left, as
  KILL_LEFT says for STEP, read from the file system and node B and not
  from the daemon's word: the directory's listing, whether
  --manifest-out was written, how far the clone got in the bucket, and
  from head on that the re-run's head is the kill's; and that snap/ct's
  pins are exactly the holders the course made so far, this clone's
  among them: a stray pin the re-run would drop is caught here, the
  next look at #219, S1); rerun_STEP (the
  same command again ended 0); said_STEP (the re-run says made or found
  as KILL_LEFT has it, and "its volume on this node found" at volume
  alone); kept_record and kept_volume (the file clone the kill left is
  the re-run's, byte for byte: since #221 the re-run takes this
  clone's record as it is, so at record the volume it makes has the
  identity the record names, and at volume the volume is taken back);
  found_record (the same command a third time at record ends 0 and says
  its volume on this node found: the daemon's own look compares the
  volume file's id with the record's, so the identity is pinned from the
  disk and not from the re-run's word, #225's review S4); shape_STEP and
  reads_STEP. Without the hook, kills FAILED: a daemon with clone has
  had --kill-at in its test-hooks build since #210, and every build the
  rig makes has the test hooks (the next look at #219, S3).

clrefuse: refused_LABEL for other (a name another volume's), self (the
source's name), nosnap (no snap/nosuch), othersnap (a name that is a
clone of ct, asked for ct2), manlen and manhash (ct's manifest spoiled
in the bucket): the run ended 1, made nothing in its directory, and
no pin of the snapshot names its holder. ctl_manifest_back: the
manifest put back, a clone of ct ends 0 and holds the published
manifest (the refusals above were the manifest's). empty_refused (ct0,
published with an empty manifest, without --without-manifest: refused,
the error names the option) and empty_best_effort (with it: made, the
line says best effort, --manifest-out empty, snap/ct0 pinned).
here_LABEL for dother (a directory of another clone), dcreate (one
`skyzfsd create` made), dstray (one with a stray file) and wunit (one
on a ZFS dataset whose statfs block, wunit-bsize.txt, is 128 KiB): what
the directory holds, or its file system, decides before anything is
placed (M3.2f, the lead's rule), so the run ended 1 for the reason
HERE_WHY has, said "Nothing was done" and not that the clone is kept
in object storage (KEPT_SAID, in the daemon's words), left the
directory's listing as it was before and a record it held (the file
clone, dother and dnoplace) byte for byte, and left nothing anywhere: no pin of ct by its holder, no superblock, clone
base or head of it in the bucket. here_dnoplace: a directory holding
only a record of this clone (manback's, with clr-np's name and volume
id), for a clone the bucket does not have: the place only finds (#221),
so it is refused as here_LABEL, in its own words ("Nothing was pinned
or made"). For wunit, a dataset whose block is not 128 KiB is
here_wunit ERROR, and the lines after it are judged all the same.
here_dremote: manback's finished clone asked of the same store under
another endpoint name (localhost for 127.0.0.1; the daemon compares
the place as text), with --manifest-out: refused from what the
directory holds (#221's review, F1) for that reason, the place its file
`remote` names being the one remote-dremote.before holds, "Nothing was
done", not KEPT_SAID, --manifest-out not written, the directory, its
record and `remote` as they were, and what the course's bucket holds of
clr-mb (superblock, clone base, log, the pins of ct) the same as
before. A daemon without that look finds the clone in that bucket,
writes --manifest-out and is refused late in the words of a kept clone
(#225's review, S1). ctl_dremote: the same command with the course's
endpoint, with --manifest-out of its own, then ends 0, says its volume
on this node found and writes the published manifest, so the pair
differs in the endpoint alone (Astra on a2bea50). The other name is
localhost for 127.0.0.1, 127.0.0.1 for localhost, else the host's first
IPv4 address; with none (dremote.skipped) both lines are ERROR. The
other name must be shown to reach the course's bucket: node B's
clone-of of manback through it ends 0 and gives, byte for byte, what
the course's endpoint gave before the run, which shows manback's
superblock and clone base. Without that an ok of here_dremote is ERROR
(it shows nothing of the look), a FAILED stands, and ctl_dremote, which
does not use the other name, is judged as usual (#225's third look,
D1, D2). Each record is compared as bytes, and a copy missing where the directory's
listing names clone (or there where it does not) makes that line
ERROR. wunit_made_after: the same command as wunit, into a good
directory, ended 0 and said made: nothing of the clone had been placed.

- clone_command: this skyzfsd's help names no clone command at all
  (one it names but the rig cannot read is the rig's error, in the
  course). WAITING where the job built another commit's daemon
  (`daemon_ref`, `may-wait.txt` yes), FAILED otherwise: since #210 the
  checkout's daemon has one. Nothing else is judged.
- course_PIN: a verdict the course recorded (verdicts.tsv), FAILED.

Exit 1: a line FAILED. Exit 2: a line ERROR (the rig's own), with none
FAILED. Exit 0 otherwise.
"""
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import cache_check as cc  # noqa: E402 -- the readers and the report are the cache check's

COURSES = ('clplain', 'clkill', 'clrefuse')
STEPS = ('pin', 'superblock', 'clone-base', 'commit', 'head', 'manifest', 'record', 'volume')
# The line the hook writes to stderr before its SIGKILL (#210, clone/kill.rs).
HOOK_SAID = 'skyzfsd: test hook --kill-at: killed at '
# What a kill at each step leaves (#210: `place`, then `clone_with`; the review of #219, B1): the clone's
# directory (None: absent; 'clone': that file alone; 'volume': the record and a volume, no `remote`), whether
# --manifest-out was written, how far the clone got in the bucket (BUCKET), and what the re-run says.
KILL_LEFT = {
    'pin': (None, False, 'pin', 'made'),
    'superblock': (None, False, 'superblock', 'made'),
    'clone-base': (None, False, 'clone_base', 'made'),
    # A commit object no ref names: node B cannot tell it from clone-base.
    'commit': (None, False, 'clone_base', 'made'),
    'head': (None, False, 'head', 'found'),
    'manifest': (None, True, 'head', 'found'),
    'record': ('clone', True, 'head', 'found'),
    'volume': ('volume', True, 'head', 'found'),
}
BUCKET = ('pin', 'superblock', 'clone_base', 'head')
FOUND_HERE = ', its volume on this node found as the same command left it'
REFUSED = ('other', 'self', 'nosnap', 'othersnap', 'manlen', 'manhash')
# The reason each of clrefuse's refusals must give, in the daemon's words
# (bins/skyzfsd/src/clone.rs). A refusal for any other reason, a store
# that did not answer among them, shows nothing of the check the case is
# named for, even with exit 1, nothing made and no pin.
REFUSED_WHY = {
    'other': re.compile(r"is not a clone\. The name is another volume's"),
    'self': re.compile(r"is the snapshot's own volume"),
    'nosnap': re.compile(r'is not published: there is no ref'),
    'othersnap': re.compile(r'is a clone of another volume or snapshot'),
    'manlen': re.compile(r'the manifest of .* holds (\d+) bytes, and its row says (\d+)'),
    'manhash': re.compile(r'the manifest of .* does not have the hash its row records'),
}
# clrefuse's refusals decided before anything is placed (M3.2f): what
# the directory holds, or its file system's block. Each must leave
# nothing anywhere, and say so ("Nothing was done") and not that the
# clone is kept in object storage (KEPT_SAID).
HERE_REFUSED = ('dother', 'dcreate', 'dstray', 'wunit', 'dnoplace')
HERE_WHY = {
    'dother': re.compile(r'holds the clone \S+ of the snapshot \S+ of \S+, not this clone'),
    'dnoplace': re.compile(r'is not there, where the record of this clone in the directory says it was placed'),
    'dcreate': re.compile(r"holds a volume with no clone's record"),
    'dstray': re.compile(r'holds stray, which neither a clone nor a create leaves there'),
    'wunit': re.compile(r'is on a file system with blocks of (\d+) bytes'),
}
NOTHING_DONE = 'Nothing was done'
# dnoplace is refused by the place, which only finds (#221): it says so in its own words.
NOTHING_SAID = {'dnoplace': 'Nothing was pinned or made'}
# dremote: a finished clone asked of another bucket than its file `remote` names (#221's review, F1).
REMOTE_WHY = re.compile(r"holds this clone's volume, but its place in object storage \((\S+/remote)\) names "
                        r"(volume \S+ \(\S+\) in bucket \S+ at \S+), not (volume \S+ \(\S+\) in bucket \S+ at \S+)\. "
                        r"Nothing was done")
# The daemon's sentence of a kept clone: `The clone {remote} is in object storage, ...`, where Remote's Display is
# `volume NAME (ID) in bucket B at E` (bins/skyzfsd/src/remote.rs; #225's review, B2).
# What node B says where its log stops (exit 4): the commit and the
# condition (skyzfs-nodeb's log, `unreadable`).
NODEB_STOP = re.compile(r'the commit ([0-9a-f]{64}) (is not there|holds bytes of another hash|does not decode)')


def stop_point(err):
    """The commit and the condition node B named where its log stopped, from what it said; None where it named
    none, or more than one."""
    found = set(NODEB_STOP.findall(err))
    return found.pop() if len(found) == 1 else None


KEPT_SAID = re.compile(r'The clone volume \S+ \(\S+\) in bucket \S+ at \S+ is in object storage')
# The block the ZFS dataset of wunit must give: above the largest write
# unit (65536), or the case shows nothing of the check.
WUNIT_BSIZE = 131072
# What the course records of a start with object storage down
# (start-1.txt, start-ctl.txt): anything else is the rig's own error.
STARTS = {'ready': 'came ready and said nothing of the rings', 'rings': 'said it could not read the labels\' rings',
          'none': 'was not ready in time', 'ended': 'ended'}
T = 'ct'
HEX64 = cc.HEX64
RigError = cc.RigError


def read_run(cdir, label):
    """A clone run's files -> {'rc', 'out', 'err', 'dir'} (dir None where absent), or None where it did not run."""
    rc = cc.text(cdir, f'clone-{label}.rc', must=False)
    if rc is None:
        return None
    if not rc.strip().lstrip('-').isdigit():
        raise RigError(f'clone-{label}.rc is not a status: {rc!r}')
    listing = cc.text(cdir, f'clone-{label}.dir').split()
    return {'rc': int(rc), 'out': cc.text(cdir, f'clone-{label}.out'), 'err': cc.text(cdir, f'clone-{label}.err'),
            'dir': None if listing == ['absent'] else listing}


def read_of(text):
    """node B's clone-of -> {'volume', 'superblock': (size, shard) | None, 'clone_base': (vol, commit) | None}."""
    out = {}
    for ln in text.splitlines():
        f = ln.split('\t')
        if f[0] == 'volume' and len(f) == 2:
            out['volume'] = f[1]
        elif f[0] == 'superblock' and f[1:] == ['none']:
            out['superblock'] = None
        elif f[0] == 'superblock' and len(f) == 3 and f[1].isdigit() and f[2].isdigit():
            out['superblock'] = (int(f[1]), int(f[2]))
        elif f[0] == 'clone_base' and f[1:] == ['none']:
            out['clone_base'] = None
        elif f[0] == 'clone_base' and len(f) == 3 and HEX64.fullmatch(f[2]):
            out['clone_base'] = (f[1], f[2])
        else:
            raise RigError(f'a clone-of line that is not node B\'s: {ln!r}')
    if set(out) != {'volume', 'superblock', 'clone_base'}:
        raise RigError(f'clone-of said {sorted(out)}, not volume, superblock and clone_base')
    return out


def read_pins(text):
    """node B's pins -> the holders."""
    out = set()
    for ln in text.splitlines():
        f = ln.split('\t')
        if len(f) != 2 or f[0] != 'pin':
            raise RigError(f'a pins line that is not node B\'s: {ln!r}')
        if f[1] != 'none':
            out.add(f[1])
    return out


def read_snaprow(text):
    """node B's snap-row of ct -> {'ref', 'commit', 'len', 'hash', 'manifest'}."""
    out = {'ref': None, 'commit': None, 'manifest': None}
    for ln in text.splitlines():
        f = ln.split('\t')
        if f[0] == 'ref' and len(f) == 3 and HEX64.fullmatch(f[1]):
            out['ref'] = f[1]
        elif f[0] == 'snaprow' and len(f) == 8 and HEX64.fullmatch(f[4]) and f[6].isdigit():
            out.update(commit=f[4], len=int(f[6]), hash=f[7])
        elif f[0] == 'manifest' and len(f) == 4:
            out['manifest'] = f[3]
    if out['commit'] is None:
        raise RigError(f'node B finds no row of {T}: {cc.flat(text)[:200]!r}')
    return out


RECORD_KEYS = ('volume', 'volume-id', 'source', 'source-id', 'snapshot', 'commit', 'manifest-len', 'manifest-hash', 'base',
               'local-volume')


def read_record(text):
    """The file `clone` -> {key: value}; None where it is not exactly the version 1 lines: its first
    line, then the clone's name and id, the source's, the snapshot, its commit, the manifest's length
    and hash, the clone's first commit, and the local id of the volume beside it (eleven lines since
    #210's 7143c1d)."""
    lines = text.split('\n')
    if lines[-1] != '' or lines[0] != 'skyzfs-clone 1' or len(lines) != len(RECORD_KEYS) + 2:
        return None
    out = {}
    for key, ln in zip(RECORD_KEYS, lines[1:-1]):
        k, _, v = ln.partition(' ')
        if k != key or not v:
            return None
        out[k] = v
    return out


def judge_run(key, run, placed):
    """A clone that must have ended 0, saying PLACED ('made' or 'found as a clone left it')."""
    if run is None:
        return key, 'FAILED', 'the course did not run this clone'
    said = cc.flat(run['out'])
    if run['rc'] != 0:
        return key, 'FAILED', f'ended {run["rc"]}: {cc.flat(run["err"])[-300:]}'
    if f'({placed})' not in said:
        return key, 'FAILED', f'ended 0 but did not say ({placed}): {said[:300]}'
    return key, 'ok', f'ended 0: {said[:200]}'


def judge_shape(label, f, g, pins=None):
    """The bucket, the file `clone` and --manifest-out of one clone made.
    f: the course's facts (source_id, size, shard, commit, len, hash,
    manifest, name); g: the clone's (vol, of, log, pins, record, man_out).
    PINS: the holders snap/ct must have, exactly; None: the clone's own
    among them."""
    wrong = []
    of, log = g['of'], g['log']
    if of['superblock'] != (f['size'], f['shard']):
        wrong.append(f'superblock {of["superblock"]}, not the source\'s {f["size"]} bytes in shards of {f["shard"]}')
    if of['clone_base'] != (f['source_id'], f['commit']):
        wrong.append(f'clone base {of["clone_base"]}, not ({f["source_id"]}, {cc.short(f["commit"])})')
    if len(log) != 1 or log[0]['parent'] is not None:
        wrong.append(f'head\'s log holds {len(log)} commits' + (f', the last with parent {cc.short(log[-1]["parent"])}'
                                                                 if log and log[-1]['parent'] else ''))
    holder = f'clone:{g["vol"]}'
    if holder not in g['pins']:
        wrong.append(f'snap/{T} is not pinned by {holder} (pins {sorted(g["pins"])})')
    elif pins is not None and g['pins'] != pins:
        wrong.append(f'snap/{T} is pinned by {sorted(g["pins"])}, not exactly {sorted(pins)}')
    rec = g['record']
    want = {'volume': g['vol'], 'volume-id': of['volume'],
            'source': f'cut-{f["name"]}', 'source-id': f['source_id'], 'snapshot': T, 'commit': f['commit'],
            'manifest-len': str(f['len']), 'manifest-hash': f['hash'], 'base': log[0]['commit'] if log else None,
            'local-volume': g['local']}
    if g['local'] is None:
        wrong.append('the clone\'s line names no local volume id')
        del want['local-volume']
    if rec is None:
        wrong.append('the file clone is not there or not of version 1')
    else:
        wrong += [f'clone says {k} {rec.get(k)}, not {v}' for k, v in want.items() if rec.get(k) != v]
    if g['man_out'] is None:
        wrong.append('no --manifest-out')
    elif g['man_out'] != f['manifest']:
        wrong.append(f'--manifest-out holds {len(g["man_out"])} bytes that are not the published manifest\'s')
    if wrong:
        return f'shape_{label}', 'FAILED', '; '.join(wrong)
    return f'shape_{label}', 'ok', (f'{f["size"]} bytes, a clone of {cc.short(f["commit"])}, head '
                                    f'{cc.short(log[0]["commit"])} with no parent and the base of the file clone, '
                                    f'pinned by {holder}' + ('' if pins is None else f' and {len(pins) - 1} other') +
                                    ', the manifest written out')


def judge_reads(key, got, err, want):
    """ct's files read through a clone against the manifest's digests."""
    if got is None:
        return key, 'FAILED', 'ct\'s files were not read through the clone'
    if err:
        return key, 'FAILED', f'reading ct\'s files through the clone failed: {cc.flat(err)[:300]}'
    same, d = cc.compare_sums(want, got)
    if not same:
        return key, 'FAILED', d.replace('in the seed', 'in the manifest').replace('cache volume', 'clone')
    return key, 'ok', f'{len(want)} files, each as the manifest has it'


def judge_refused(key, run, pins, why=None):
    """A clone that must be refused: ended 1, nothing in its directory, its holder pinning nothing (PINS: the
    holders of the snapshot it asked for), and where WHY (a pattern) is given, for that reason."""
    if run is None:
        return key, 'FAILED', 'the course did not run this clone'
    wrong = []
    if run['rc'] != 1:
        wrong.append(f'ended {run["rc"]}, not 1')
    elif why is not None:
        m = why.search(cc.flat(run['err']))
        if m is None:
            wrong.append('refused, but not for the reason the case is named for')
        elif m.groups() and m.group(1) == m.group(2):
            wrong.append(f'refused for a length of {m.group(1)} bytes that is the row\'s own')
    if run['dir'] is not None:
        wrong.append(f'its directory holds {run["dir"]}')
    holder = f'clone:{run["vol"]}'
    if holder in pins:
        wrong.append(f'{holder} pins the snapshot')
    if wrong:
        return key, 'FAILED', '; '.join(wrong) + f': {cc.flat(run["out"] + run["err"])[:300]}'
    return key, 'ok', f'ended 1, nothing made, no pin: {cc.flat(run["err"])[:200]}'


def judge_here(key, run, before, g, why, bsize=None, nothing=NOTHING_DONE, record=(None, None)):
    """here_LABEL: a clone refused for what its directory holds or for its file system, before anything is placed.
    run: its run; before: the directory's listing before it (None: absent); g: node B's facts of its volume right
    after (clone_of); why: HERE_WHY's pattern; bsize: for wunit, the block the dataset's statfs gave; nothing:
    the words that say nothing was done; record: the directory's file clone before and after the run (None where
    there was none), which must be the same bytes."""
    if bsize is not None and bsize != WUNIT_BSIZE:
        return key, 'ERROR', (f'the ZFS dataset of {key} gives a block of {bsize} bytes, not {WUNIT_BSIZE}: the case '
                              f'shows nothing of the write unit check')
    wrong = []
    err = cc.flat(run['err'])
    if run['rc'] != 1:
        wrong.append(f'ended {run["rc"]}, not 1')
    else:
        m = why.search(err)
        if m is None:
            wrong.append('refused, but not for the reason the case is named for')
        elif bsize is not None and int(m.group(1)) != bsize:
            wrong.append(f'refused for blocks of {m.group(1)} bytes, though statfs gives {bsize}')
        if nothing not in err:
            wrong.append(f'does not say "{nothing}"')
        if KEPT_SAID.search(err):
            wrong.append('says the clone is kept in object storage')
    after = None if run['dir'] is None else sorted(run['dir'])
    if after != (None if before is None else sorted(before)):
        wrong.append(f'its directory held {"nothing" if before is None else sorted(before)} before and '
                     f'{"nothing" if after is None else after} after')
    wrong += record_wrong(record)
    holder = f'clone:{g["vol"]}'
    if holder in g['pins']:
        wrong.append(f'{holder} pins the snapshot')
    placed = [b for b, h in (('a superblock', g['of']['superblock']), ('a clone base', g['of']['clone_base']),
                             ('a head', g['log'])) if h]
    if placed:
        wrong.append('the bucket holds ' + ', '.join(placed) + ' of it')
    if wrong:
        return key, 'FAILED', '; '.join(wrong) + f': {err[:300]}'
    return key, 'ok', f'ended 1, the directory as it was, nothing in the bucket, no pin: {err[:200]}'


def record_wrong(record):
    """What is wrong with a directory's file clone across a refusal (before, after: bytes or None)."""
    if record[0] is None:
        return [] if record[1] is None else ['its directory holds a record clone it did not hold before']
    if record[1] is None:
        return ['the record clone its directory held is gone']
    return [] if record[1] == record[0] else ['the record clone its directory held changed']


def remote_place(data):
    """The file `remote` (skyzfs-remote 1, or 2 as skyzfsd writes it since M4.5f step f5; its bytes or text) -> its
    place in the daemon's words, `volume NAME (ID) in bucket B at E`. Version 2 is exactly six lines, the last
    `encryption` and a value (`none`, or the key's expectation, which the rig does not read)."""
    if isinstance(data, bytes):
        try:
            data = data.decode('utf-8')
        except UnicodeDecodeError as e:
            raise RigError(f'remote-dremote.before is not UTF-8: {e}') from None
    text = data
    lines = (text or '').splitlines()
    if not lines or lines[0] not in ('skyzfs-remote 1', 'skyzfs-remote 2'):
        raise RigError(f'remote-dremote.before is not a file remote of version 1 or 2: '
                       f'{cc.flat(text or "")[:200]!r}')
    if lines[0] == 'skyzfs-remote 2':
        keys = [ln.split(' ', 1)[0] for ln in lines[1:]]
        if (keys != ['endpoint', 'bucket', 'volume', 'id', 'encryption'] or not text.endswith('\n')
                or not lines[-1].split(' ', 1)[1:2] or not lines[-1].split(' ', 1)[1].strip()):
            raise RigError(f'remote-dremote.before is not the six lines of version 2: {cc.flat(text)[:200]!r}')
    kv = dict(ln.split(' ', 1) for ln in lines[1:] if ' ' in ln)
    if not {'endpoint', 'bucket', 'volume', 'id'} <= set(kv):
        raise RigError(f'remote-dremote.before lacks {sorted({"endpoint", "bucket", "volume", "id"} - set(kv))}')
    return f'volume {kv["volume"]} ({kv["id"]}) in bucket {kv["bucket"]} at {kv["endpoint"]}'


# A copy the rig could not read, where None means a file that is gone.
NOT_READ = object()


def judge_remote(run, before, remote, g0, g, record=(None, None), man_out=None, unread=()):
    """here_dremote: manback's finished clone asked of the same store under another endpoint name (the file `remote`
    names the course's). run: its run; before: the directory's listing before it; remote: `remote`'s bytes before and
    after (before: None where its copy was not read; after: None where it is gone, NOT_READ where its copy was not
    read); g0, g: node B's facts of the clone in the course's bucket before and after (bucket_facts: of, log and
    pins, each left out where it was not read); record: the directory's file clone before and after; man_out: its
    --manifest-out (None: not written; NOT_READ: there, and the rig cannot read it). UNREAD: what of the rig's
    evidence could not be read; REMOTE, RECORD, G0 or G is then None, or lacks that part, and only what rests on it
    is not judged: each fact whose inputs were read is compared (Codex on 8e5ddf7). A fault that the rest shows is
    still FAILED, with UNREAD added, and otherwise the line is the rig's error: a --manifest-out written does not
    hide behind a baseline missing (Astra on 44aae9a). A log before the run that node B stopped is not compared as
    a whole, but the commits it printed are: a log after whose first commits differ, or a whole one with fewer, is
    a changed bucket (Astra on 799357d), and so is one whose rows match where node B stopped at another commit
    or read the whole chain after; identical partial reads stay the rig's error (Astra on 3604d7e)."""
    key = 'here_dremote'
    if run is None:
        return key, 'FAILED', 'the course did not run this clone'
    unread = list(unread)
    printed0 = why0 = None
    if g0 is not None and 'log_stopped' in g0:
        # No whole log to hold the one after against (Astra's two stopped
        # logs on cee245a stay the rig's error), but the rows node B
        # printed before it stopped passed its hash check: where the log
        # after differs in them, the bucket changed (Astra on 799357d).
        unread.append(f'node B\'s log of {g0["vol"]} before the run ended 4, a commit it could not read: '
                      f'{g0["log_stopped"]}')
        printed0 = g0.get('log')
        why0 = g0.get('log_why')
        g0 = {k: v for k, v in g0.items() if k not in ('log', 'log_stopped', 'log_why')}
    if g0 is not None and (('log' in g0 and not g0['log'])
                           or ('pins' in g0 and f'clone:{g0["vol"]}' not in g0['pins'])):
        return key, 'FAILED', f'{g0["vol"]} had no head or no pin in the bucket before: the case shows nothing'
    wrong = []
    err = cc.flat(run['err'])
    if run['rc'] != 1:
        wrong.append(f'ended {run["rc"]}, not 1')
    else:
        m = REMOTE_WHY.search(err)
        if m is None:
            wrong.append('refused, but not for the place its file remote names')
        elif m.group(2) == m.group(3):
            wrong.append(f'refused for a place {m.group(2)} that is the one asked')
        elif remote is not None and remote[0] is not None:
            try:
                place = remote_place(remote[0])
            except RigError as e:
                unread.append(str(e))
            else:
                if m.group(2) != place:
                    wrong.append(f'says its file remote names {m.group(2)}, but it names {place}')
        if NOTHING_DONE not in err:
            wrong.append(f'does not say "{NOTHING_DONE}"')
        if KEPT_SAID.search(err):
            wrong.append('says the clone is kept in object storage')
    after = None if run['dir'] is None else sorted(run['dir'])
    if before is None or after != sorted(before):
        wrong.append(f'its directory held {"nothing" if before is None else sorted(before)} before and '
                     f'{"nothing" if after is None else after} after')
    if record is not None:
        wrong += record_wrong(record)
    if remote is not None and remote[0] is not None and remote[1] is not NOT_READ and remote[1] != remote[0]:
        wrong.append('its file remote ' + ('is gone' if remote[1] is None else 'changed'))
    if man_out is not None:
        wrong.append('wrote --manifest-out (' + ('a file the rig cannot read' if man_out is NOT_READ
                                                 else f'{len(man_out)} bytes') + ')')
    def said(k, x):
        if k == 'log':
            return f'{len(x["log"])} commits' + (f' and then one node B could not read (exit 4: {x["log_stopped"]})'
                                                if 'log_stopped' in x else '')
        return str(x[k]) if k == 'of' else f'pins {sorted(x[k])}'
    # A log after the run that node B stopped (exit 4) after a whole one
    # before: a commit the clone had is gone or changed (#225's seventh
    # look, D1).
    changed = [k for k in ('of', 'log', 'pins') if g0 is not None and g is not None and k in g0 and k in g
               and (g0[k] != g[k] or (k == 'log' and 'log_stopped' in g))]
    if printed0 is not None and g is not None and 'log' in g:
        n = min(len(printed0), len(g['log']))
        if printed0[:n] != g['log'][:n]:
            wrong.append(f'what the bucket holds of {g["vol"]} changed: the {len(printed0)} commits node B read '
                         f'before the run, before it stopped, are not the first of the {said("log", g)} after')
        elif 'log_stopped' not in g or len(g['log']) != len(printed0):
            # The rows both printed match, but node B stopped at another
            # commit, or read the whole chain after: a commit it could not
            # read became readable, or one it read did not (Astra on
            # 3604d7e). Only identical partial reads stay the rig's error.
            wrong.append(f'what the bucket holds of {g["vol"]} changed: node B read {len(printed0)} commits before '
                         f'the run and then stopped (exit 4), and {said("log", g)} after')
        elif why0 is not None and g.get('log_why') is not None and why0 != g['log_why']:
            # The same rows and the same depth, but node B named another
            # commit, or another condition of it, where it stopped (Astra on
            # ba16ac4). Where it named none the line stays the rig's error.
            wrong.append(f'what the bucket holds of {g["vol"]} changed: node B stopped after the same '
                         f'{len(printed0)} commits both times, but said the commit {why0[0]} {why0[1]} before the run '
                         f'and the commit {g["log_why"][0]} {g["log_why"][1]} after')
    if changed:
        wrong.append(f'what the bucket holds of {g["vol"]} changed: '
                     + ', '.join(said(k, g0) for k in changed) + ' before; '
                     + ', '.join(said(k, g) for k in changed) + ' after')
    if wrong:
        return key, 'FAILED', '; '.join(wrong) + ('; and not read: ' + '; '.join(unread) if unread else '') + \
            f': {err[:300]}'
    if unread:
        return key, 'ERROR', 'not judged, the rig\'s evidence not read: ' + '; '.join(unread)
    return key, 'ok', (f'ended 1, the directory, its record and its file remote as they were, no --manifest-out, '
                       f'the bucket as it was: {err[:200]}')


def judge_found(key, run, man=False, want=None):
    """A finished clone's same command again: ended 0 and said its volume on this node found. With WANT (the
    published manifest), it was asked with --manifest-out, which must hold WANT (MAN: what it holds, None where it
    was not written, NOT_READ where it is there and the rig cannot read it; Astra on a2bea50). The run's status and
    words are judged before the manifest, so an unread manifest leaves a FAILED of the run standing (Astra on
    799357d)."""
    if run is None:
        return key, 'FAILED', 'the course did not run this clone'
    if run['rc'] != 0:
        return key, 'FAILED', f'ended {run["rc"]}, not 0: {cc.flat(run["err"])[-300:]}'
    if FOUND_HERE not in run['out']:
        return key, 'FAILED', f'ended 0, but did not say its volume on this node found: {cc.flat(run["out"])[:300]}'
    if want is not None:
        if man is NOT_READ:
            return key, 'ERROR', 'ended 0, its volume found, but its --manifest-out cannot be read: not judged'
        if man is None:
            return key, 'FAILED', f'ended 0, its volume found, but wrote no --manifest-out: {cc.flat(run["out"])[:200]}'
        if man != want:
            return key, 'FAILED', f'ended 0, its volume found, but --manifest-out holds {len(man)} bytes that are ' \
                                  'not the published manifest\'s'
        return key, 'ok', f'ended 0, its volume on this node found, --manifest-out the published manifest: ' \
                          f'{cc.flat(run["out"])[:200]}'
    return key, 'ok', f'ended 0, its volume on this node found: {cc.flat(run["out"])[:200]}'


def other_name_reaches(cdir, f):
    """other_name_unchecked, with a file there that cannot be read (read_bytes' RigError) said as what is wrong
    (Astra on 4ef6db6)."""
    try:
        return other_name_unchecked(cdir, f)
    except RigError as e:
        return str(e)


def other_name_unchecked(cdir, f):
    """Whether the other name of the course's endpoint reaches its bucket: node B's clone-of of manback's clone through
    it (of-dremote-ep) must end 0 and be, byte for byte, what the course's own endpoint gave before the run
    (of-dremote-0), and that must show manback's volume id (its record's, record-dremote.before; Astra on 44aae9a),
    superblock and clone base (the source's size, shard, volume and commit): two reads that both find nothing are
    the same bytes from any bucket (#225's third look, D2; Astra on 70b16e4). '' where it does, else what is
    wrong, which makes an ok of here_dremote the rig's error: a name that
    serves something else shows nothing of the look (#225's review, N2; Astra on 5a8295c)."""
    base = read_bytes(cdir, 'of-dremote-0.txt')
    if base is None:
        return 'the course\'s own clone-of of manback before the run is missing: no of-dremote-0.txt'
    try:
        of = read_of(base.decode('utf-8'))
    except (UnicodeDecodeError, RigError) as e:
        return f'the course\'s own clone-of of manback before the run cannot be read: {e}'
    if of['superblock'] != (f['size'], f['shard']) or of['clone_base'] != (f['source_id'], f['commit']):
        return (f'the course\'s own clone-of of manback before the run shows superblock {of["superblock"]} and '
                f'clone base {of["clone_base"]}, not manback\'s: a read through the other name has nothing to match')
    # Another clone of the same snapshot has the same superblock and clone
    # base; only its volume id tells it from manback's (Astra on 44aae9a).
    rec = read_bytes(cdir, 'record-dremote.before')
    try:
        rec = None if rec is None else read_record(rec.decode('utf-8'))
    except UnicodeDecodeError:
        rec = None
    if rec is None:
        return 'manback\'s record before the run is missing or not of version 1: no volume id to match'
    if of['volume'] != rec['volume-id']:
        return (f'the course\'s own clone-of of manback before the run shows volume {of["volume"]}, not '
                f'{rec["volume-id"]} that manback\'s record names: it is another clone\'s')
    rc = read_bytes(cdir, 'of-dremote-ep.rc')
    rc = None if rc is None else rc.decode('utf-8', 'replace')
    got = read_bytes(cdir, 'of-dremote-ep.txt')
    if rc is None or got is None:
        return 'the other name of the endpoint was not read through: no of-dremote-ep'
    if rc.strip() != '0':
        return (f'node B\'s clone-of through the other name of the endpoint ended {cc.flat(rc)}: '
                f'{cc.flat(got.decode("utf-8", "replace"))[-200:]}')
    if got != base:
        return 'node B\'s clone-of through the other name of the endpoint differs from the course\'s endpoint\'s'
    return ''


def judge_dremote(cdir, name):
    """here_dremote from the course's files. Its file remote is held as bytes: a text read hides a changed line
    ending (#225's review, N1; Astra on 5a8295c). The copy of `remote`, the record and node B's reads of the bucket
    that are missing or unreadable are passed to judge_remote as unread, so that what the run itself shows is still
    judged (Astra on 44aae9a); the run's own files and the listing still raise RigError."""
    run = run_vol(cdir, 'dremote')
    before = read_listing(cc.text(cdir, 'clone-dremote.before'))
    unread = []
    remote = []
    for w in ('before', 'after'):
        try:
            data = read_bytes(cdir, f'remote-dremote.{w}')
            if data is None:
                unread.append(f'remote-dremote.{w} is missing')
        except RigError as e:
            unread.append(str(e))
            data = None
        remote.append(data)
    remote = (remote[0], NOT_READ if remote[1] is None else None if remote[1] == b'absent\n' else remote[1])
    # A clone the course did not run is judge_remote's FAILED.
    recs = (None, None)
    if run is not None:
        try:
            recs = records(cdir, 'dremote', before, run['dir'])
        except RigError as e:
            unread.append(str(e))
            recs = None
    bucket = [bucket_facts(cdir, facts, f'clr-mb-{name}', unread) for facts in ('dremote-0', 'dremote')]
    # A --manifest-out that is there was written, read or not (Astra on
    # 799357d).
    try:
        man = read_bytes(cdir, 'man-dremote.out')
    except RigError:
        man = NOT_READ
    return judge_remote(run, before, remote, bucket[0], bucket[1], recs, man, unread)


def bucket_facts(cdir, facts, vol, unread):
    """Node B's reads of VOL's of, log and pins (of-, log-, pins-FACTS.txt), each alone: a fact whose file is missing
    or cannot be read is left out and named in UNREAD, and the others stand (Codex on 8e5ddf7). Node B writes at
    least one line for each, so an empty file was not read. A log is read where node B ended it with 0 or 4
    (log-FACTS.rc), and any other status, or none, leaves it not read (Codex on cee245a). 4 is node B's finding that
    a commit of the clone is not there, holds bytes of another hash or does not decode (log_on): the log then holds
    the commits above that one, perhaps none, and g['log_stopped'] says what node B said; judge_remote holds it as
    evidence about the bucket (#225's seventh look, D1)."""
    g = {'vol': vol}
    for k, parse in (('of', read_of), ('log', cc.read_log), ('pins', read_pins)):
        try:
            got = cc.text(cdir, f'{k}-{facts}.txt')
            stopped = None
            if k == 'log':
                rc = cc.text(cdir, f'log-{facts}.rc', must=False)
                if rc is None or rc.strip() not in ('0', '4'):
                    err = cc.text(cdir, f'log-{facts}.err', must=False) or ''
                    raise RigError('node B\'s log ' + ('left no status' if rc is None else f'ended {cc.flat(rc)}')
                                   + f', not 0 or 4: {cc.flat(err)[-200:]}')
                if rc.strip() == '4':
                    # The status is the finding; what node B said is read
                    # on its own (Astra on 799357d).
                    try:
                        said_err = cc.text(cdir, f'log-{facts}.err', must=False) or ''
                        stopped = cc.flat(said_err)[-200:]
                        g['log_why'] = stop_point(said_err)
                    except OSError as e:
                        stopped = f'(what node B said, log-{facts}.err, cannot be read: {e})'
            if not got.strip() and stopped is None:
                raise RigError('it is empty, and node B writes at least one line')
            g[k] = parse(got)
            if stopped is not None:
                g['log_stopped'] = stopped
        except (RigError, OSError) as e:
            unread.append(f'node B\'s read of the bucket ({k}-{facts}.txt): {e}')
    return g


def read_bytes(cdir, fn):
    """FN's bytes, or None where it is not there; RigError where it is there and cannot be read (Astra on
    4ef6db6)."""
    p = os.path.join(cdir, fn)
    if not os.path.exists(p):
        return None
    try:
        with open(p, 'rb') as fh:
            return fh.read()
    except OSError as e:
        raise RigError(f'{fn} cannot be read: {e}') from None


def records(cdir, label, before, after):
    """A refusal's record: the directory's file clone before (record-LABEL.before) and after (record-LABEL.txt),
    as bytes (Astra on a2bea50: a text read hides a changed line ending). BEFORE, AFTER: the directory's listings
    (None: absent). A copy that is missing where its listing names clone, or there where it does not, is the rig's
    error: missing evidence is not an unchanged record."""
    out = []
    for fn, listing in ((f'record-{label}.before', before), (f'record-{label}.txt', after)):
        data = read_bytes(cdir, fn)
        listed = listing is not None and 'clone' in listing
        if listed != (data is not None):
            raise RigError(f'{fn} is {"missing" if data is None else "there"}, though the directory\'s listing '
                           f'{"names" if listed else "does not name"} clone')
        out.append(data)
    return tuple(out)


def read_listing(text):
    """clone-LABEL.before -> the names it lists, or None where the directory was absent."""
    listing = text.split()
    return None if listing == ['absent'] else listing


def may_wait(cdir, why):
    """(VERDICT, DETAIL) for something the daemon's help lacks: WAITING where the job built another commit's daemon,
    which may be older than the clone command (may-wait.txt yes), else FAILED."""
    if (cc.text(cdir, 'may-wait.txt', must=False) or '').strip() == 'yes':
        return 'WAITING', why + ' (a daemon built from daemon_ref)'
    return 'FAILED', why + ': the daemon built from the checkout has it since #210, or the rig could not read its help'


def judge_kill_steps(usage):
    """kill_steps: the steps the help lists after --kill-at are STEPS, in order: a step the daemon adds later is
    not skipped without a word."""
    m = re.search(r'--kill-at ([a-z|-]+)', usage)
    listed = tuple(m.group(1).split('|')) if m else ()
    if listed != STEPS:
        return 'kill_steps', 'FAILED', f'the help lists {"|".join(listed) or "nothing"} after --kill-at, the course ' \
                                       f'kills at {"|".join(STEPS)}'
    return 'kill_steps', 'ok', 'the help lists the eight steps the course kills at'


def judge_kill(step, run):
    key = f'kill_{step}'
    if run is None:
        return key, 'FAILED', 'the course did not run it'
    said = re.search(rf'^skyzfsd: test hook --kill-at: killed at {re.escape(step)}$', run['err'], re.M)
    if run['rc'] != 137 or not said:
        return key, 'FAILED', (f'ended {run["rc"]} (137 is a kill at the hook)'
                               + ('' if said else f', and no line "{HOOK_SAID}{step}"')
                               + f': {cc.flat(run["err"])[-300:]}')
    return key, 'ok', f'ended 137: {said.group(0)}'


def reached(g, rc):
    """How far a clone got in the bucket (BUCKET's index, -1: nothing), or a string that says why it is not a
    prefix of BUCKET. g: clone_of's facts; rc: node B's log's exit."""
    if rc == 4:
        return 'node B\'s log could not read the commit head names'
    have = (f'clone:{g["vol"]}' in g['pins'], g['of']['superblock'] is not None, g['of']['clone_base'] is not None,
            bool(g['log']))
    n = have.index(False) if False in have else len(have)
    if any(have[n:]):
        return 'the bucket holds ' + ', '.join(b for b, h in zip(BUCKET, have) if h) + ', not a prefix of ' + \
            ', '.join(BUCKET)
    return n - 1


def judge_left(step, kill, gk, rc, man, rerun_log, f, holders):
    """left_STEP: what the kill at STEP left. kill: its run (dir); gk: node B's facts after it (clone_of); rc:
    their log's exit; man: its --manifest-out bytes or None; rerun_log: node B's log after the re-run; holders:
    the holders the course made so far, this clone's among them, which must be snap/ct's pins exactly."""
    want_dir, want_man, want_bucket, _ = KILL_LEFT[step]
    wrong = []
    if gk['pins'] != holders:
        extra, lack = sorted(gk['pins'] - holders), sorted(holders - gk['pins'])
        wrong.append('snap/ct\'s pins after the kill ' + '; '.join(
            ([f'add {", ".join(extra)}'] if extra else []) + ([f'lack {", ".join(lack)}'] if lack else [])))
    listing = None if kill['dir'] is None else set(kill['dir'])
    if want_dir is None and listing is not None:
        wrong.append(f'its directory holds {sorted(listing)}, not absent')
    elif want_dir == 'clone' and listing != {'clone'}:
        held = 'nothing' if listing is None else sorted(listing)
        wrong.append(f'its directory holds {held}, not the file clone alone')
    elif want_dir == 'volume' and (listing is None or not {'clone', 'volume'} <= listing or 'remote' in listing):
        wrong.append(f'its directory holds {"nothing" if listing is None else sorted(listing)}, not the record and a '
                     f'volume without remote')
    if want_man and man != f['manifest']:
        wrong.append('--manifest-out ' + ('not written' if man is None else 'not the published manifest'))
    elif not want_man and man is not None:
        wrong.append('--manifest-out written')
    got = reached(gk, rc)
    want = BUCKET.index(want_bucket)
    if isinstance(got, str):
        wrong.append(got)
    elif got != want:
        wrong.append(f'the bucket holds the clone up to {BUCKET[got] if got >= 0 else "nothing"}, not {want_bucket}')
    elif want_bucket == 'head':
        kh = [c['commit'] for c in gk['log']]
        rh = [c['commit'] for c in rerun_log]
        if len(kh) != 1 or kh != rh:
            wrong.append(f'head holds {[cc.short(c) for c in kh]} after the kill, {[cc.short(c) for c in rh]} after '
                         f'the re-run')
    if wrong:
        return f'left_{step}', 'FAILED', '; '.join(wrong)
    return f'left_{step}', 'ok', (f'directory {"absent" if listing is None else " ".join(sorted(listing))}, '
                                  f'--manifest-out {"written" if want_man else "not written"}, the bucket up to '
                                  f'{want_bucket}' + (', the re-run\'s head the kill\'s' if want_bucket == 'head'
                                                      else '') + f', {len(holders)} pins, the holders made so far')


def judge_said(step, run):
    """said_STEP: the re-run's word against KILL_LEFT."""
    out = run['out']
    placed = 'made' if '(made)' in out else 'found' if '(found as a clone left it)' in out else 'neither'
    here = FOUND_HERE in out
    want_placed, want_here = KILL_LEFT[step][3], step == 'volume'
    said = placed + (', its volume on this node found' if here else '')
    if (placed, here) != (want_placed, want_here):
        want = want_placed + (', its volume on this node found' if want_here else '')
        return f'said_{step}', 'FAILED', f'said {said}, not {want}: {out[:200]}'
    return f'said_{step}', 'ok', said


def judge_kept(step, kill_rec, rerun_rec):
    """kept_STEP (record, volume): the file clone the kill left, against the re-run's (the raw texts)."""
    key = f'kept_{step}'
    a = None if kill_rec is None else read_record(kill_rec)
    b = None if rerun_rec is None else read_record(rerun_rec)
    if a is None or b is None:
        return key, 'FAILED', (f'the file clone {"the kill left" if a is None else "after the re-run"} is not there '
                               f'or not of version 1')
    # Since #221 the re-run takes this clone's record as it is, the local
    # volume it names included, at record as at volume.
    if kill_rec != rerun_rec:
        return key, 'FAILED', ('the re-run\'s record is not the one the kill left: ' +
                               (', '.join(k for k in RECORD_KEYS if a[k] != b[k]) or 'the same keys, other bytes'))
    took = 'taken back' if step == 'volume' else 'made under the record\'s identity'
    return key, 'ok', (f'the record the kill left is the re-run\'s, base {cc.short(a["base"])}, '
                       f'local volume {a["local-volume"]} {took}')


def judge_plain(f):
    """clplain's lines but the node B ones."""
    out = []
    s1, sc = f['start_1'], f['start_ctl']
    if s1 not in STARTS:
        out.append(('labels_present', 'ERROR', f'start-1.txt says {s1!r}, not one of {", ".join(STARTS)}'))
    else:
        out.append(('labels_present', 'ok' if s1 == 'ready' else 'FAILED',
                    f'serve 1 of the clone, with object storage down, {STARTS[s1]}'))
    if sc not in STARTS:
        out.append(('ctl_labels_absent', 'ERROR', f'start-ctl.txt says {sc!r}, not one of {", ".join(STARTS)}'))
    else:
        out.append(('ctl_labels_absent', 'FAILED' if sc == 'ready' else 'CAUGHT',
                    f'a cache volume of the source\'s head, with object storage down, {STARTS[sc]}'
                    + (': the check cannot tell a start that needs the store' if sc == 'ready' else '')))
    st = f['end']
    up, whole = cc.num(st, 'uploaded'), cc.num(st, 'uploaded_whole')
    zeros = st.get('upload_zero_blocks')
    ok = (up or 0) >= 1 and st.get('upload_rule') == 'delta' and st.get('upload_state') == 'idle' \
        and st.get('cuts_held') == '0' and zeros in (None, '0')
    out.append(('first_upload', 'ok' if ok else 'FAILED',
                f'serve 1 uploaded {up}, {whole} whole (present blocks only), last rule {st.get("upload_rule")}, '
                f'{st.get("upload_state")}, {st.get("cuts_held")} held, {zeros} zero blocks'))
    log, first = f['end_log'], f['first']
    if not log or log[-1]['commit'] != first or len(log) < 2:
        out.append(('lineage', 'FAILED', f'head\'s log holds {len(log)} commits, down to '
                    f'{cc.short(log[-1]["commit"]) if log else "none"}, not above the first commit {cc.short(first)}'))
    else:
        out.append(('lineage', 'ok', f'{len(log) - 1} commits above the first commit {cc.short(first)}, '
                                     f'the lowest one\'s parent'))
    head = log[0]['commit'] if log else None
    out.append(('base_is_head', 'ok' if f['vol2'] == head and head else 'FAILED',
                f'serve 2\'s base {cc.short(f["vol2"])}, head {cc.short(head)}'))
    out.append(judge_refused('served_refused', f['served'], set()))
    out.append(('source_untouched', 'ok' if f['seed_head'] == f['source_end'] else 'FAILED',
                f'cut-{f["name"]}\'s head {cc.short(f["source_end"])} at the end, the seed\'s {cc.short(f["seed_head"])}'))
    want, clend, wrote = f['ct_sums'], f['clend'], f['wrote']
    kept = [n for n in want if n != wrote]
    wrong = [n for n in kept if clend.get(n) != want[n]]
    if wrote not in want or wrote not in clend or clend[wrote] == want[wrote]:
        wrong.append(f'{wrote} (written over)')
    out.append(('base_content', 'FAILED' if wrong else 'ok',
                f'not as they must be in clend: {wrong[:5]}' if wrong else
                f'{len(kept)} files of ct as ct held them, {wrote} written over'))
    return out


def facts(rdir, cdir, name, dev_bytes):
    row = read_snaprow(cc.text(cdir, 'snaprow-ct.txt'))
    with open(os.path.join(cdir, 'manifest-ct.published'), 'rb') as fh:
        manifest = fh.read()
    of = read_of(cc.text(cdir, 'of-source.txt'))
    if of['superblock'] is None or of['superblock'][0] != dev_bytes:
        raise RigError(f'the source\'s superblock {of["superblock"]} is not of the device\'s {dev_bytes} bytes')
    if row['ref'] != row['commit'] or row['manifest'] != 'matches':
        raise RigError(f'snap/{T} names {cc.short(row["ref"])}, its row {cc.short(row["commit"])}, the manifest '
                       f'{row["manifest"]}: the publish is not whole')
    return {'name': name, 'source_id': of['volume'], 'size': dev_bytes, 'shard': of['superblock'][1],
            'commit': row['commit'], 'len': row['len'],
            'hash': row['hash'], 'manifest': manifest, 'ct_sums': cc.read_sums(manifest.decode(errors='replace'))}


def clone_of(cdir, facts, label, vol):
    """What node B found of VOL (of-, log-, pins-FACTS) and what the clone run LABEL wrote (record-, man-LABEL)."""
    man = os.path.join(cdir, f'man-{label}.out')
    man_out = None
    if os.path.exists(man):
        with open(man, 'rb') as fh:
            man_out = fh.read()
    rec = cc.text(cdir, f'record-{label}.txt', must=False)
    said = re.search(r', volume ([0-9a-f]{32}),', cc.text(cdir, f'clone-{label}.out', must=False) or '')
    return {'vol': vol, 'local': said.group(1) if said else None, 'of': read_of(cc.text(cdir, f'of-{facts}.txt')),
            'log': cc.read_log(cc.text(cdir, f'log-{facts}.txt')),
            'pins': read_pins(cc.text(cdir, f'pins-{facts}.txt')),
            'record': None if rec is None else read_record(rec), 'man_out': man_out}


def run_vol(cdir, label):
    run = read_run(cdir, label)
    if run is not None:
        run['vol'] = cc.text(cdir, f'clone-{label}.args').splitlines()[0]
    return run


def read_of_sums(cdir, label):
    got = cc.text(cdir, f'read-{label}.sha256', must=False)
    return (None if got is None else cc.read_sums(got)), (cc.text(cdir, f'read-{label}.err', must=False) or '').strip()


def judge_course(name, rdir, cdir, dev_bytes, rep, node_b=None):
    f = facts(rdir, cdir, name, dev_bytes)
    if name == 'clplain':
        run = run_vol(cdir, 'plain')
        rep.put(*judge_run('clone_made', run, 'made'))
        rep.put(*judge_shape('plain', f, clone_of(cdir, 'plain', 'plain', f'clone-{name}'), {f'clone:clone-{name}'}))
        st1 = cc.text(cdir, 'start-1.txt').strip()
        f.update(start_1=st1, start_ctl=cc.text(cdir, 'start-ctl.txt').strip(),
                 end=cc.read_status(cc.text(cdir, 'end-status.txt')),
                 end_log=cc.read_log(cc.text(cdir, 'log-end.txt')),
                 first=cc.read_copied(cc.text(cdir, 'first-ref.txt')),
                 vol2=cc.read_volume(cc.text(cdir, 'volume-2.txt')), served=run_vol(cdir, 'served'),
                 seed_head=cc.read_head(cc.text(cdir, 'seed-row.txt')),
                 source_end=cc.read_head(cc.text(cdir, 'source-row-end.txt')),
                 clend=cc.read_sums(cc.text(cdir, 'clend.sha256')), wrote=cc.text(cdir, 'wrote.txt').strip())
        got, err = read_of_sums(cdir, 'plain')
        rep.put(*judge_reads('reads_source', got, err, f['ct_sums']))
        for line in judge_plain(f):
            rep.put(*line)
        if node_b is not None:
            node_b(f, rep)
    elif name == 'clkill':
        rep.put(*judge_run('again_first', run_vol(cdir, 'again-1'), 'made'))
        run = run_vol(cdir, 'again')
        rep.put(*judge_run('again_found', run, 'found as a clone left it'))
        holders = {f'clone:clk-again-{name}'}
        rep.put(*judge_shape('again', f, clone_of(cdir, 'again', 'again', f'clk-again-{name}'), set(holders)))
        got, err = read_of_sums(cdir, 'again')
        rep.put(*judge_reads('reads_again', got, err, f['ct_sums']))
        if cc.text(cdir, 'kill-hook.txt').strip() != 'yes':
            rep.put('kills', 'FAILED', 'this skyzfsd has clone but no clone --kill-at: no step was killed (every '
                                       'build the rig makes has the test hooks, and clone has had the hook since #210)')
            return
        rep.put(*judge_kill_steps(cc.text(cdir, 'clone-usage.txt')))
        for step in STEPS:
            vol = f'clk-{step}-{name}'
            holders.add(f'clone:{vol}')
            kill = run_vol(cdir, f'{step}-kill')
            rep.put(*judge_kill(step, kill))
            run = run_vol(cdir, step)
            g = None if run is None else clone_of(cdir, step, step, vol)
            if kill is not None:
                # Judged whatever the re-run did: what the kill left is read before it.
                gk = clone_of(cdir, f'{step}-kill', f'{step}-kill', vol)
                rc = cc.text(cdir, f'log-{step}-kill.rc').strip()
                rep.put(*judge_left(step, kill, gk, int(rc) if rc.isdigit() else rc, gk['man_out'],
                                    [] if g is None else g['log'], f, set(holders)))
            if run is None or run['rc'] != 0:
                rep.put(f'rerun_{step}', 'FAILED', 'the same command again did not run' if run is None else
                        f'the same command again ended {run["rc"]}: {cc.flat(run["err"])[-300:]}')
                continue
            rep.put(f'rerun_{step}', 'ok', 'the same command again ended 0')
            rep.put(*judge_said(step, run))
            if step in ('record', 'volume'):
                rep.put(*judge_kept(step, cc.text(cdir, f'record-{step}-kill.txt', must=False),
                                    cc.text(cdir, f'record-{step}.txt', must=False)))
            if step == 'record':
                rep.put(*judge_found('found_record', run_vol(cdir, 'record-again')))
            rep.put(*judge_shape(step, f, g, set(holders)))
            got, err = read_of_sums(cdir, step)
            rep.put(*judge_reads(f'reads_{step}', got, err, f['ct_sums']))
    else:
        pins_ct = read_pins(cc.text(cdir, 'pins-refuse.txt'))
        pins_ct2 = read_pins(cc.text(cdir, 'pins-refuse2.txt'))
        pins_ct0 = read_pins(cc.text(cdir, 'pins-refuse0.txt'))
        for label in REFUSED:
            rep.put(*judge_refused(f'refused_{label}', run_vol(cdir, label),
                                   pins_ct2 if label == 'othersnap' else pins_ct, REFUSED_WHY[label]))
        run = run_vol(cdir, 'manback')
        line = judge_run('ctl_manifest_back', run, 'made')
        if line[1] == 'ok':
            line = ('ctl_manifest_back',) + judge_shape('manback', f, clone_of(cdir, 'refuse', 'manback',
                                                                                f'clr-mb-{name}'))[1:]
        rep.put(*line)
        bsize = cc.text(cdir, 'wunit-bsize.txt').strip()
        if not bsize.isdigit():
            raise RigError(f'wunit-bsize.txt is not a size: {bsize!r}')
        for label in HERE_REFUSED:
            run = run_vol(cdir, label)
            if run is None:
                rep.put(f'here_{label}', 'FAILED', 'the course did not run this clone')
                continue
            before = read_listing(cc.text(cdir, f'clone-{label}.before'))
            try:
                recs = records(cdir, label, before, run['dir'])
            except RigError as e:
                rep.put(f'here_{label}', 'ERROR', str(e))
                continue
            rep.put(*judge_here(f'here_{label}', run, before,
                                clone_of(cdir, label, label, run['vol']), HERE_WHY[label],
                                int(bsize) if label == 'wunit' else None, NOTHING_SAID.get(label, NOTHING_DONE),
                                recs))
        skipped = cc.text(cdir, 'dremote.skipped', must=False)
        if skipped is not None:
            for k in ('here_dremote', 'ctl_dremote'):
                rep.put(k, 'ERROR', f'not run: {cc.flat(skipped)[:200]}')
        else:
            try:
                line = judge_dremote(cdir, name)
            except RigError as e:
                # The daemon's own file, or the rig's copy of it, that
                # cannot be read: this line's, not the course's (#225's
                # review, N1).
                line = ('here_dremote', 'ERROR', str(e))
            # Without a read through the other name that shows manback's
            # clone, an ok shows nothing of the look; a FAILED still stands,
            # and the control does not use the other name (#225's third
            # look, D1).
            reach = other_name_reaches(cdir, f)
            if reach and line[1] == 'ok':
                line = (line[0], 'ERROR', f'{reach}; refused as asked, but that shows nothing of the look')
            elif reach and line[1] == 'FAILED':
                line = (line[0], line[1], f'{line[2]}; and {reach}')
            rep.put(*line)
            try:
                man = read_bytes(cdir, 'man-dremotectl.out')
            except RigError as e:
                man, why = NOT_READ, str(e)
            line = judge_found('ctl_dremote', run_vol(cdir, 'dremotectl'), man, f['manifest'])
            rep.put(*(line if man is not NOT_READ or line[1] != 'ERROR' else (line[0], line[1], f'{line[2]}: {why}')))
        rep.put(*judge_run('wunit_made_after', run_vol(cdir, 'wunitok'), 'made'))
        run = run_vol(cdir, 'empty')
        line = judge_refused('empty_refused', run, pins_ct0)
        if line[1] == 'ok' and '--without-manifest' not in run['err']:
            line = (line[0], 'FAILED', f'refused without naming --without-manifest: {cc.flat(run["err"])[:300]}')
        rep.put(*line)
        run = run_vol(cdir, 'emptyok')
        line = judge_run('empty_best_effort', run, 'made')
        if line[1] == 'ok':
            man = cc.text(cdir, 'man-emptyok.out', must=False)
            pinned = f'clone:clr-e-{name}' in pins_ct0
            if 'best effort' not in run['out'] or man != '' or not pinned:
                line = (line[0], 'FAILED', f'made, but the line says best effort: {"best effort" in run["out"]}, '
                                           f'--manifest-out {"absent" if man is None else f"{len(man)} bytes"}, '
                                           f'pinned: {pinned}')
        rep.put(*line)


def judge_first(failed, imported, copies):
    """ctl_first: node B on rig-first, the clone's first commit (ct as published), a whole pool without clend.
    CAUGHT where it fails at the snapshot, with the import and every copy passing; else FAILED."""
    if failed == 'snapshot' and imported and copies:
        return 'CAUGHT', 'node B on rig-first imports a whole pool with no clend'
    if failed is None:
        return 'FAILED', ('node B on rig-first, the clone\'s first commit, passed every stage: the check cannot tell '
                          'the first commit from head')
    return 'FAILED', (f'node B on rig-first failed at {failed}' + ('' if imported else ', and did not import')
                      + ('' if copies else ', and a copy failed') + ': the clone\'s first commit is not a whole pool')


def node_b_lines(rdir):
    def run(f, rep):
        import nodeb_check
        node = nodeb_check.NodeB(rdir, None)
        vol = f'clone-{f["name"]}'
        seen = node.verify(vol, 'head', 'clend', f['clend'], damaged=False, userland_first=True)
        whole = all(seen.ok(s) for s in nodeb_check.STAGES)
        rep.put('nodeb_head', 'ok' if whole else 'FAILED', seen.text())
        if seen.hung:
            raise RigError(f'node B\'s {seen.hung} on head did not end: the control is not run on this machine')
        seen = node.verify(vol, 'rig-first', 'clend', f['clend'], damaged=False, userland_first=True)
        verdict, d = judge_first(seen.failed(), seen.ok('import'), seen.ok('copies'))
        rep.put('ctl_first', verdict, f'{d}: {seen.text()}')
    return run


def main():
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    cdir = os.path.join(rdir, 'k')
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a clone course: {name}')
        if not re.fullmatch(r'\d+', sys.argv[5]):
            raise RigError(f'DEV_BYTES is not a number: {sys.argv[5]!r}')
        for pin, why in cc.read_verdicts(cc.text(cdir, 'verdicts.tsv', must=False) or ''):
            rep.put(f'course_{pin}', 'FAILED', why)
        if cc.text(cdir, 'clone-cmd.txt').strip() != 'yes':
            rep.put('clone_command', *may_wait(cdir, 'this skyzfsd\'s help has no clone command (M3.2, #210): '
                                                     'nothing to judge'))
        else:
            judge_course(name, rdir, cdir, int(sys.argv[5]), rep, node_b_lines(rdir))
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
