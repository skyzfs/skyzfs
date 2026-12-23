#!/usr/bin/env python3
"""The sweep rig's judge (M4.T0's sweep courses, docs/skyzfs-sweep-courses-plan.md
§2): course S0, `srestart`, a forced sweep at a restart, judged EXACT;
courses S1 and S2, `splain`, a retired snapshot collected and nothing a
root reaches deleted, and `skillput`, S1's segment phase: the segments a
killed upload left are collected; and S14, `senc`, splain's acts on an
encrypted volume (below, after S0's).

    sweep_check.py NAME DIR LOG BASE DEV_BYTES     (cut-record.sh's CUT_CHECK)
    sweep_check.py last-write PUT_LOG REFS_KEY     (the course's quiet wait)
    sweep_check.py quiet-after OBJECTS STATUS REFS_KEY

The course (sweep-record.sh's rec_srestart) loads a pool through a daemon
that uploads but does not sweep (instance 1), exports it, lets the
uploader come to rest and stops it with SIGTERM. A second instance serves
the volume with `--sweep` (and `--sweep-first-s 86400`, so that no sweep
runs but the ones asked) and nothing writes to the device. After the
quiet premise it forces a sweep (`skyzfsd sweep --force`), stops the
daemon, and node B checks the store at rest with `fsck --exact`. A
restart empties the daemon's known window of 64 cuts (`publish.rs:592`),
so the roots are the refs and head's parent alone: the question is
whether that sweep leaves exactly their closure, which §4's final
account of the soak rests on. The answer is recorded either way
(`s0_answer`), and this judge says what each answer means.

The evidence (the plan's §2): E1, every request the daemon sent to
object storage, through the counting proxy (`proxy/put-log.tsv`,
put_count.py's columns, CLOCK_MONOTONIC); E2, node B's `objects` listing
(sizes and the store's times); E3, node B's `fsck --exact` and `fsck`;
E5, the status's `sweep*` keys. E3 is computed by the same mark as the
sweep: it is not independent of the daemon.

**Premises** (the rig's; a miss is an ERROR line and exit 2, and the pins
are then shown NOT JUDGED with what they saw). `fsck --exact` marks with
no age margin and none of a running daemon's own roots, so on a correct
daemon it reports a key as `extra` in these cases, each a premise here:

- `premise_garbage`: instance 1 committed at least 3 cuts (E1: 3 `commit/`
  PUTs answered), so that the restart has commits beyond head and head's
  parent to collect: without them the question is not asked.
- `premise_sweep_on`: the second instance sweeps (`sweep_sweeping 1`).
- `premise_quiet_before`: no PUT or POST but of `refs` sent or answered
  in the 35 s before the judged sweep was asked (E1): 15 s of the
  sweep's age margin, a third of the lease's 30 s (how far the sweep's
  reference, the `LastModified` of `refs`, can lag) and 10 s of slack.
- `premise_quiet_after`, the check that decides: every key but `refs` in
  E2's listing after the sweep is older than `sweep_last_reference_ms`
  less 16 s (the margin and a second of slack), both on the store's
  clock. A key kept for its age is an `extra` of `fsck --exact` on a
  correct daemon. The course sweeps again (three tries at most) while it
  does not hold; the judged sweep is its last.
- `premise_window`: the second instance committed at most two cuts before
  the judged sweep (E1): its known window then holds no commit but head
  and head's parent, which are roots anyway. More would be `extra`.
- `premise_no_publish`: no publish pending at the sweep (`publish_pending`
  0 or absent from the status): a pending publish's commit and manifests
  are the daemon's roots and no row's.
- `premise_no_reader`: no reader pin row (`skyzfs/reader/`) before the
  judged sweep nor at rest (node B `rows`): one expired within the sweep's
  margin keeps its commit at the sweep and not in `fsck --exact`.
- `premise_no_cut_after`: no cut committed between the judged sweep and
  the fsck: no `commit/` PUT begun after the ask (E1), and head as node B
  read it after the sweep is head at rest. Such a cut makes the old
  head's parent an `extra`.

**Pins** (FAILED is a verdict, exit 1): `pin_stops` (both instances end
0 on SIGTERM), `pin_sweep_accepted` (the ask is answered `accepted`),
`pin_sweep_done` (E5: the judged sweep was forced and ended `done`),
`pin_exact` (S0: `fsck --exact` at rest exits 0 with no line but
`fsck clean`), `pin_fsck` (plain `fsck`, every ref's closure, clean).

**Controls** (the table EXPECTED; one that differs from it is exit 1):
each rule above given the run's own evidence with one thing falsified,
which must give `caught`: `ctl_extra` (one planted key added to E2 and
named `extra` in E3, the exit code left 0), `ctl_missing` (a key of E2
named `missing`), `ctl_young` (a key of E2 put 10 s before the
reference), `ctl_busy` (a segment PUT 10 s before the ask added to E1),
`ctl_window` (three commits of the second instance added to E1),
`ctl_cut_after` (a commit PUT after the ask added to E1), `ctl_reader`
(a reader row), `ctl_pending` (a publish pending). `ctl_store_extra` is
the one control on the real store: after the judged evidence was taken,
the rig PUT a key under the volume's prefix that nothing reaches
(`planted-key.txt`, straight to MinIO) and ran `fsck --exact` again: it
must name exactly that key more, and the exact rule must catch it.

INFO lines: `s0_answer`, `s0_cut_came` (whether the second instance
committed a cut, the plan's "recorded beside the verdict"),
`s0_deleted` (E1's DELETEs of the judged sweep by phase beside E5's
counts), `s0_sweep` (E5), `s0_tries`, `s0_e1_e2` (E2 at rest against
what E1 put and did not delete).

**splain** (S1 and S2; sweep-record.sh's rec_splain). One serve, with
`--sweep --sweep-first-s 86400` (as srestart's second: no sweep runs but
the one asked, so E1's DELETEs after the ask are that sweep's alone),
loads a pool, publishes t1 and then t2 (publish_agent.py's flow, as
pretire's), reads both snapshot rows with node B (`t1-row.txt`,
`t2-row.txt`: each names its commit and its SnapId), retires t1, exports
the pool and lets the uploader come to rest. After the quiet premise's
wait (35 s with no PUT but of refs, more than the plan's 20 s: the
reference, `LastModified` of refs, can lag the sweep by a third of the
lease), node B lists the store (`sweep-1-objects-before.tsv`), the rig
asks one forced sweep, and node B lists the store again
(`sweep-1-objects.tsv`) and its refs (`refs-after-sweep.txt`). The serve
ends on SIGTERM, and at rest node B lists the store, its refs, `fsck`
and `fsck --exact`. A snapshot's two keys are `snap/<SnapId>` and
`skyzfs/manifest/<SnapId>`, both of the phase `manifest`.

- Premises: `premise_published` (t1 and t2 answered `done`, their rows
  name that commit and a SnapId, t1's retire answered `retired`),
  `premise_sweep_on`, `premise_one_sweep` (no DELETE before the ask, no
  sweep ended before it), `premise_listed_before` (the keys of t1 and t2
  listed before the sweep), `premise_t1_old` (t1's keys older than
  `sweep_last_reference_ms` less 16 s: the age margin keeps neither).
- Pins: `pin_stops`, `pin_sweep_accepted`, `pin_sweep_done` (forced,
  done, `sweep_last_given_up 0`); S1: `pin_t1_collected` (t1's keys
  DELETEd, answered 2xx, after the ask (E1), and listed neither after
  the sweep nor at rest (E2)), `pin_t2_kept` (t2's keys listed after
  the sweep and at rest, and no DELETE of either sent), `pin_counts`
  (E5's `sweep_last_deleted_<phase>` is E1's count of keys DELETEd in
  that phase, each once, and no DELETE of a key outside the phases);
  S2: `pin_closure` (no DELETE sent of the commit of any ref node B
  listed after the sweep or at rest, and each listed at rest: the part
  of a closure the rig can name, as no node B command lists one),
  `pin_not_put_again` (no key the sweep DELETEd, answered 2xx, is PUT
  or POSTed again after its DELETE was sent, answered or not (E1): a
  key the daemon writes again after the sweep deleted it was one a
  root still wanted; in splain nothing writes after the sweep, while a
  course that writes on may see a content-addressed node or commit made
  anew, which this rule would then have to tell apart), `pin_fsck`
  (plain `fsck` clean; `fsck --exact` names nothing missing and is not
  refused; its extras, the commits the daemon's known window
  kept, are INFO, `splain_exact`), `pin_nodeb_snap_t2` and
  `pin_nodeb_head` (E4: node B reads snap/t2 and head whole, imports
  each, mounts POOL@t2 and holds its files against t2's manifest, then
  every copy of every block; nodeb_check.NodeB, run as the publish
  rig's check runs it).
- Controls: `ctl_keep_all` (the listing from before the sweep given as
  the one after and at rest), `ctl_manifest_by_name` (t1's two keys kept
  in both listings and their DELETEs taken out of E1, as a daemon with
  MANIFESTS_BY_NAME would leave them; the plan has no daemon plant for
  it), `ctl_missing` (head's commit taken out of E2 at rest and its
  DELETE added to E1). Each must be `caught`.
- INFO: `splain_deleted` (E1 by phase / E5), `splain_exact`,
  `splain_sweep`. splain's garbage is in the phases manifest (t1's
  keys) and, where the uploader left any, node; its seg count is
  expected 0/0. The plan's S1 pins the segment phase with the course
  skillput (below), and `splain_deleted` names its pins.

**skillput** (S1's segment phase; sweep-record.sh's rec_skillput).
Instance 1 serves without `--sweep`, with a writer on the pool, and is
killed by its test hook after its fifth segment PUT has landed
(`--kill-at-upload put:5`, ukillput's act): the segments it PUT after
its last commit are named by no commit. Segment keys are ULIDs made anew
for each PUT (the engine's `new_segment_id`), so instance 2 never PUTs
them again. Instance 2 takes the device over, serving with `--sweep
--sweep-first-s 86400` (no sweep but the one asked), the writer stops,
t2 is published (publish_agent.py's flow), the pool is exported and the
uploader comes to rest; after the quiet premise's wait one forced sweep,
judged as splain's (E1's DELETEs after the ask are that sweep's alone),
and at rest node B's listing, refs, `fsck` and `fsck --exact`.

- Premises: `premise_restart` (instance 1 was killed by its hook,
  `killed_rc 137` and the hook's words in serve.log, and instance 2 is
  another process that took the device over: a new process's known
  window starts empty, `publish.rs:592`), `premise_orphans` (at least
  one `seg/` PUT of instance 1, answered 2xx, begun after the last
  `commit/` PUT it began (E1): the segment phase has garbage),
  `premise_published` (t2 answered `done`), `premise_sweep_on`,
  `premise_one_sweep`, `premise_listed_before` (every orphan listed
  before the sweep), `premise_orphans_old` (every orphan older than
  `sweep_last_reference_ms` less 16 s).
- Pins: `pin_stops` (instance 2 ends 0 on SIGTERM),
  `pin_sweep_accepted`, `pin_sweep_done`; S1: `pin_seg_collected` (every
  orphan DELETEd, answered 2xx, after the ask (E1), and listed neither
  after the sweep nor at rest (E2)), `pin_counts` (E5's
  `sweep_last_deleted_<phase>` is E1's count in each phase, the segment
  phase's not 0: the line that splain's `splain_deleted` only shows);
  S2: `pin_closure`, `pin_not_put_again`, `pin_fsck`,
  `pin_nodeb_snap_t2` and `pin_nodeb_head`, as splain's.
- Controls: `ctl_seg_kept` (the listing from before the sweep given as
  the one after and at rest), `ctl_missing` (as splain's). Each must be
  `caught`.
- INFO: `skillput_orphans` (the orphans, the last commit, the key the
  hook named), `skillput_exact`, `skillput_sweep`.

**senc** (S14; sweep-record.sh's rec_senc). splain on an encrypted
volume: the create, the serve and node B's reads take one passphrase
file. Every premise, pin and control of splain is judged as there; and,
from what node B read before the sweep (`map` of every commit on head's
chain, `maps/`, by `refs-maps.txt` and `maps-log.tsv`;
`clone-of --plain`, `plain-read.txt`) and the status's
encryption keys (version 32):

- Premises: `premise_chain` (the log's rows are the one chain from head
  to the first commit, each map's parent its row's, so none was left out),
  `premise_carried` (those commits hold data; asked where `pin_maps` holds), and
  `premise_segments_old` (every segment listed after the sweep is older
  than its reference less 16 s, so none was kept for its age and S11's
  equality is asked).
- Pins: `pin_encrypted` (`encryption 1` and a `key_id` before and after
  the sweep, and node B's `--plain` refused in the words of an encrypted
  volume), `pin_auth` (every `auth_failures_*`, `refs_replay_refusals_*`,
  `refs_refused`, `refs_walk_missing`, `accept_refs_refused` and
  `sb_refused` 0 after the sweep), `pin_mark` (`refs_seq_mark` after the
  sweep not under `refs_seq_high` before the ask: the sweep writes
  `refs.mark` before its first DELETE. Its order against the DELETE is not
  seen), `pin_maps` (node B reads the chain and maps each commit, by
  eff_check.py's reader and rule: the data within the plaintext of its
  segments, `map_data_bytes` the sum of the data runs. Where it fails,
  what needs the maps is NOT JUDGED: `pin_uploaded` and its control
  always, `pin_stored_lengths` and the maps' controls with no map left),
  `pin_stored_lengths` (each segment's stored length by node B is the
  PUT's, E1, and the listing's, E2), `pin_slices` (S11 on sealed
  segments: E2's sizes after the sweep sum to `sweep_last_segment_bytes`,
  and their plaintext, n = T - 16 x ceil(T / (64 KiB + 16)), to live +
  dead slice bytes), `pin_uploaded` (the stored bytes uploaded are at most
  1.5 times the plaintext data the commits carry: U is every PUT's offered bytes
  before the ask (E1), answered or not, nodes, refs, lease renewals and
  manifests with the segments, the data carried the `map_data_bytes` of
  every commit on head's chain. The encryption's overhead so counts
  against the 1.5. This is not design §9's criterion 1, whose L is the
  blocks ZFS holds allocated: a block that a commit carries and ZFS freed
  counts here and not there, which for the same bytes uploaded lowers the
  ratio and hides waste of that kind. The bytes uploaded differ too: here
  every PUT before the ask, there a window's cuts without lease renewals
  and publishes. So this ratio can read lower or higher than criterion
  1's, which is the efficiency rig's).
- Controls: splain's three and one for each of the pins above:
  `ctl_plain`, `ctl_auth`, `ctl_mark`, `ctl_map_short` (a map whose
  segments' bytes are under its data), `ctl_stored_length` (a segment
  offered without its tags), `ctl_stored_sizes` (the dead slices taken
  from the stored sizes, as the engine's plant STORED_SIZES takes them),
  `ctl_uploaded` (a byte over 1.5 times). Each must be `caught`.
- INFO: `senc_uploaded_plain` (pin_uploaded's figure with the tags and
  envelopes taken off, beside the status's `put_bytes_crypto`),
  `senc_store`, `senc_deleted`, `senc_exact`, `senc_sweep`.
- A map without the line `segment_bytes stored` is the rig's error.

results.tsv gets the lines (KEY, VERDICT, DETAIL), which cut_summary.py
prints. Each detail says what it rests on: `server`, `rig` (a premise),
or `check` (a control). Exit 0: every line holds. Exit 1: a verdict.
Exit 2: the rig's own error, which is also what any exception ends in.
"""
import os
import re
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import eff_check  # noqa: E402
import nodeb_check  # noqa: E402

COURSES = ('srestart', 'splain', 'skillput', 'senc')
QUIET_BEFORE_NS = 35 * 10**9
QUIET_AFTER_MS = 16_000
WINDOW_MAX = 2
GARBAGE_MIN = 3
READER_PREFIX = 'skyzfs/reader/'
PLANTED = 'rig/ctl-extra'
CONTROLS = ('ctl_extra', 'ctl_missing', 'ctl_young', 'ctl_busy', 'ctl_window', 'ctl_cut_after', 'ctl_reader',
            'ctl_pending', 'ctl_store_extra')
SPLAIN_CONTROLS = ('ctl_keep_all', 'ctl_manifest_by_name', 'ctl_missing')
SKILLPUT_CONTROLS = ('ctl_seg_kept', 'ctl_missing')
SENC_CONTROLS = SPLAIN_CONTROLS + ('ctl_plain', 'ctl_auth', 'ctl_mark', 'ctl_map_short', 'ctl_stored_length',
                                   'ctl_stored_sizes', 'ctl_uploaded')
COURSE_CONTROLS = {'srestart': CONTROLS, 'splain': SPLAIN_CONTROLS, 'skillput': SKILLPUT_CONTROLS,
                   'senc': SENC_CONTROLS}
# control -> course -> what it must give: 'caught', or a tuple of the
# answers allowed while runs have not shown which (none here).
EXPECTED = {}
for _course, _controls in COURSE_CONTROLS.items():
    for _c in _controls:
        EXPECTED.setdefault(_c, {})[_course] = 'caught'
WRITES = ('PUT', 'POST')
PHASES = ('manifest', 'commit', 'node', 'seg')
# splain's snapshots: t1 published and retired, t2 published and kept.
SPLAIN_GONE, SPLAIN_KEPT = 't1', 't2'
# skillput: the snapshot instance 2 publishes, which node B reads (E4), and
# the words of the hook that killed instance 1 (kill.rs, `killed`).
SKILLPUT_SNAP = 't2'
SKILLPUT_KILLED_BY = 'test hook --kill-at-upload: killed after segment PUT 5 landed'
ULID = re.compile(r'[0-9A-HJKMNP-TV-Z]{26}')
HEX64 = re.compile(r'[0-9a-f]{64}')


class RigError(Exception):
    """The rig's own error: exit 2."""


def flat(text):
    return ' '.join(str(text).split())


# ------------------------------------------------------------------ readers
def read_put_log(text):
    """put_count.py's log -> [request dicts], by seq. The `total` line is skipped."""
    out = []
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip() or line.startswith('total\t'):
            continue
        f = line.split('\t')
        if len(f) != 12:
            raise RigError(f'put-log.tsv line {n} has {len(f)} columns, not 12: {line[:120]!r}')
        try:
            out.append({'seq': int(f[0]), 'begin': int(f[1]), 'end': int(f[2]), 'method': f[3], 'key': f[4],
                        'offered': int(f[5]), 'status': f[8], 'outcome': f[9]})
        except ValueError:
            raise RigError(f'put-log.tsv line {n} does not read: {line[:120]!r}')
    return sorted(out, key=lambda r: r['seq'])


def read_objects(text):
    """node B's `objects` -> {key: (size or None, mtime_ms or None)}."""
    out = {}
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        f = line.split('\t')
        if len(f) != 4 or f[0] != 'obj':
            raise RigError(f'objects line {n} does not read: {line[:120]!r}')
        fig = [None if v == '-' else int(v) for v in f[2:]]
        out[f[1]] = (fig[0], fig[1])
    return out


def read_status(text):
    out = {}
    for line in text.splitlines():
        k, _, v = line.partition(' ')
        if k and k not in out:
            out[k] = v.strip()
    return out


def reader_rows(text):
    """node B's `rows --prefix skyzfs/reader/` -> the reader rows' keys."""
    return [f[1] for f in (ln.split('\t') for ln in text.splitlines()) if len(f) >= 2 and f[0] == 'meta'
            and f[1].startswith(READER_PREFIX)]


def head_of(text):
    """node B's `row` -> its head line's fields after `head`, or None."""
    for line in text.splitlines():
        f = line.split('\t')
        if f[0] == 'head':
            return ' '.join(f[1:])
    return None


def read_tries(text):
    """sweep-tries.tsv -> [(k, ask_ns, answer, quiet)]."""
    out = []
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        f = line.split('\t')
        if len(f) != 4 or not f[0].isdigit() or not f[1].isdigit():
            raise RigError(f'sweep-tries.tsv line {n} does not read: {line[:120]!r}')
        out.append((int(f[0]), int(f[1]), f[2], f[3]))
    return out


def phase_of(key):
    """The sweep's phase that deletes KEY (sweep.rs, `Phase::prefixes`), by its name under the volume's prefix
    `skynbd/v1/<volume>/`: `manifest` for `snap/` and `skyzfs/manifest/`, then `commit`, `node`, `seg`; None for
    any other key."""
    f = key.split('/', 3)
    rest = f[3] if len(f) == 4 else ''
    if rest.startswith(('snap/', 'skyzfs/manifest/')):
        return 'manifest'
    for p in ('commit', 'node', 'seg'):
        if rest.startswith(f'{p}/'):
            return p
    return None


# ------------------------------------------------------------------ rules
def is_write(r, refs_key):
    return r['method'] in WRITES and r['key'] not in (refs_key, '-')


def last_write(e1, refs_key):
    """The CLOCK_MONOTONIC ns at which the last PUT or POST but of refs ended; 0 for none."""
    return max((r['end'] for r in e1 if is_write(r, refs_key)), default=0)


def commits(e1, since=None, until=None):
    """The `commit/` PUTs answered, begun in [since, until), the first of each key (a retry that the store
    answered twice is one commit)."""
    seen, out = set(), []
    for r in e1:
        if r['method'] == 'PUT' and r['outcome'] == 'ok' and phase_of(r['key']) == 'commit' \
                and (since is None or r['begin'] >= since) and (until is None or r['begin'] < until) \
                and r['key'] not in seen:
            seen.add(r['key'])
            out.append(r)
    return out


def quiet_before(e1, refs_key, ask):
    """-> what broke the 35 s of quiet before the ask: writes but of refs that were under way in it."""
    return [f"{r['method']} {r['key']} seq {r['seq']} ended {(ask - r['end']) / 1e9:.1f} s before the ask"
            for r in e1 if is_write(r, refs_key) and r['end'] > ask - QUIET_BEFORE_NS and r['begin'] < ask]


def quiet_after(objects, reference_ms, refs_key):
    """-> the keys but refs not older than the sweep's reference less 16 s (and a reference that does not read)."""
    if not isinstance(reference_ms, int) or reference_ms <= 0:
        return [f'sweep_last_reference_ms is {reference_ms!r}, not a time']
    bad = []
    for k, (_, mtime) in sorted(objects.items()):
        if k == refs_key:
            continue
        if mtime is None:
            bad.append(f'{k} has no time')
        elif mtime >= reference_ms - QUIET_AFTER_MS:
            bad.append(f'{k} put {(reference_ms - mtime) / 1000:.1f} s before the reference')
    return bad


def window(e1, serve2, ask):
    """-> the second instance's commits before the ask, where more than WINDOW_MAX.

    E1 shows only the commits the instance PUT. A held cut that its start
    check finds committed already (`driver.rs`, `upload_found_committed`)
    enters the known window too, with no PUT. In this course none can be
    held: instance 1 is stopped by SIGTERM after a drain to `cuts_held 0`
    (end_row), and nothing writes to the device after.
    """
    c = commits(e1, serve2, ask)
    if len(c) <= WINDOW_MAX:
        return []
    return [f"{len(c)} commits: {', '.join(r['key'].rsplit('/', 1)[-1][:12] for r in c)}"]


def cut_after(e1, ask, head_sweep, head_rest):
    bad = [f"commit {r['key'].rsplit('/', 1)[-1][:12]} PUT {(r['begin'] - ask) / 1e9:.1f} s after the ask"
           for r in commits(e1, ask)]
    if head_sweep is None or head_rest is None:
        bad.append(f'head not read (after the sweep: {head_sweep}, at rest: {head_rest})')
    elif head_sweep != head_rest:
        bad.append(f'head after the sweep {head_sweep} is not head at rest {head_rest}')
    return bad


def publish_pending(status):
    v = status.get('publish_pending')
    if v is None:
        return []
    if not v.isdigit():
        return [f'publish_pending reads {v!r}']
    return [f'publish_pending {v}'] if int(v) > 0 else []


def readers(*texts):
    return [k for t in texts for k in reader_rows(t)]


def judge_exact(text, rc):
    """S0's account: `fsck --exact` exits 0 and says nothing but `fsck clean`."""
    lines = [ln for ln in text.splitlines() if ln.strip()]
    bad = []
    if rc != 0:
        bad.append(f'exit {rc}')
    if not lines or lines[-1] != 'fsck\tclean':
        bad.append(f"last line {lines[-1] if lines else 'none'!r}")
    findings = [ln for ln in lines if ln != 'fsck\tclean']
    if findings:
        kinds = {}
        for ln in findings:
            kinds.setdefault(ln.split('\t', 1)[0], []).append(ln.split('\t', 1)[-1])
        bad.extend(f"{len(v)} {k}: {', '.join(v[:4])}{' ...' if len(v) > 4 else ''}" for k, v in sorted(kinds.items()))
    return bad


def findings_of(text):
    """`fsck --exact`'s finding lines, without its summary."""
    return {ln for ln in text.splitlines() if ln.strip() and not ln.startswith('fsck\t')}


def plant_seen(rest_text, planted_text, planted_rc, key):
    """-> what the real planted key's `fsck --exact` failed to show: exactly that key more, `extra`."""
    bad = []
    more = findings_of(planted_text) - findings_of(rest_text)
    fewer = findings_of(rest_text) - findings_of(planted_text)
    if more != {f'extra\t{key}'}:
        bad.append(f"the findings it added are {sorted(more) or 'none'}, not extra {key}")
    if fewer:
        bad.append(f'findings gone: {sorted(fewer)}')
    if planted_rc != 1:
        bad.append(f'exit {planted_rc}, not 1')
    return bad


# ------------------------------------------------------------------ splain's rules
def read_refs(text):
    """node B's `refs` -> {name: commit}."""
    out = {}
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        f = line.split('\t')
        if len(f) != 3 or not HEX64.fullmatch(f[1]) or not f[2].isdigit():
            raise RigError(f'refs line {n} is not a name, a commit and a generation: {line[:120]!r}')
        out[f[0]] = f[1]
    return out


def snap_id_of(text):
    """node B's `snap-row` -> (the row's commit, its SnapId), each None where the row names none."""
    for line in text.splitlines():
        f = line.split('\t')
        if f[0] == 'snaprow' and len(f) == 8:
            return (f[4] if HEX64.fullmatch(f[4]) else None), (f[5] if ULID.fullmatch(f[5]) else None)
    return None, None


def snap_keys(prefix, snap_id):
    """A snapshot's two keys, which the phase `manifest` deletes together (sweep.rs, Phase::Manifests)."""
    return [f'{prefix}snap/{snap_id}', f'{prefix}skyzfs/manifest/{snap_id}']


def deletes(e1, key, since=None, ok=False):
    """E1's DELETEs of KEY (begun at or after SINCE; answered 2xx with OK)."""
    return [r for r in e1 if r['method'] == 'DELETE' and r['key'] == key
            and (since is None or r['begin'] >= since) and (not ok or r['outcome'] == 'ok')]


def collected(keys, listings, e1, ask):
    """S1: KEYS are in no listing of LISTINGS ([(label, objects)], E2), and each was DELETEd, answered 2xx, by the
    sweep asked at ASK (E1)."""
    bad = []
    for k in keys:
        bad.extend(f'{k} listed {label}' for label, objs in listings if k in objs)
        if not deletes(e1, k, ask, ok=True):
            bad.append(f'{k}: no DELETE answered 2xx after the ask (E1)')
    return bad


def kept(keys, listings, e1):
    """S1: KEYS are in every listing of LISTINGS (E2), and no DELETE of any was sent, answered or not (E1)."""
    bad = []
    for k in keys:
        bad.extend(f'{k} not listed {label}' for label, objs in listings if k not in objs)
        d = deletes(e1, k)
        if d:
            bad.append(f"{k} DELETEd (E1 seq {d[0]['seq']}, {d[0]['outcome']})")
    return bad


def deleted_by_phase(e1, ask):
    """-> ({phase: the keys DELETEd and answered 2xx at or after ASK, each once}, [the keys DELETEd at or after ASK
    that are in no phase]). A key DELETEd twice (the S3 client's retry) counts once."""
    keys, odd = {p: set() for p in PHASES}, []
    for r in e1:
        if r['method'] != 'DELETE' or r['begin'] < ask:
            continue
        p = phase_of(r['key'])
        if p is None:
            odd.append(r['key'])
        elif r['outcome'] == 'ok':
            keys[p].add(r['key'])
    return {p: len(v) for p, v in keys.items()}, odd


def counts_differ(e1, ask, status):
    """S1: E5's `sweep_last_deleted_<phase>` is E1's count of keys DELETEd in that phase by the sweep asked at ASK,
    and the sweep sent no DELETE of a key outside the four phases."""
    got, odd = deleted_by_phase(e1, ask)
    bad = [f'a DELETE of {k}, which no phase deletes' for k in odd]
    for p in PHASES:
        v = status.get(f'sweep_last_deleted_{p}')
        if v is None or not v.isdigit():
            bad.append(f'sweep_last_deleted_{p} reads {v!r}')
        elif int(v) != got[p]:
            bad.append(f'{p}: E5 {v}, E1 {got[p]}')
    return bad


def closure_touched(prefix, ref_maps, rest, e1):
    """S2, on what the rig can name of each live ref's closure, its commit object (no node B command lists a
    closure; E4 and E3 hold the rest): for every ref of REF_MAPS ([(label, {name: commit})]), no DELETE of its
    commit was sent, answered or not (E1), and the commit is listed at rest (E2)."""
    bad, said = [], set()
    for label, refs in ref_maps:
        for name, c in sorted(refs.items()):
            k = f'{prefix}commit/{c}'
            d = deletes(e1, k)
            for why in ([f"DELETEd (E1 seq {d[0]['seq']}, {d[0]['outcome']})"] if d else []) + \
                    ([] if k in rest else ['not listed at rest']):
                if (name, c, why) not in said:
                    said.add((name, c, why))
                    bad.append(f"{name}'s commit {c[:12]} ({label}) {why}")
    return bad


def put_again(e1, ask):
    """S2: each key DELETEd and answered 2xx at or after ASK that a PUT or POST (answered or not) names again,
    begun at or after that DELETE was sent (E1)."""
    bad, said = [], set()
    for d in e1:
        if d['method'] != 'DELETE' or d['outcome'] != 'ok' or d['begin'] < ask or d['key'] in said:
            continue
        again = [r for r in e1 if r['method'] in WRITES and r['key'] == d['key'] and r['begin'] >= d['begin']]
        if again:
            said.add(d['key'])
            bad.append(f"{d['key']} DELETEd (E1 seq {d['seq']}) and {again[0]['method']} again (seq "
                       f"{again[0]['seq']}, {again[0]['outcome']}, {(again[0]['begin'] - d['begin']) / 1e9:.1f} s "
                       'after the DELETE was sent)')
    return bad


def fsck_missing(fsck_text, fsck_rc, exact_text):
    """S2's E3: plain `fsck` clean, and `fsck --exact` names nothing missing and was not refused. Its extras are
    not splain's question: the daemon's known window keeps commits that fsck --exact, with no in-process roots,
    names extra."""
    bad = [f'fsck: {b}' for b in judge_exact(fsck_text, fsck_rc)]
    lines = [ln for ln in exact_text.splitlines() if ln.strip()]
    if not lines or not lines[-1].startswith('fsck\t'):
        bad.append(f"fsck --exact: no summary line (last {lines[-1] if lines else 'none'!r})")
    bad.extend(f'fsck --exact: {ln}' for ln in lines if ln.split('\t', 1)[0] in ('missing', 'refused')
               or ln == 'fsck\trefused')
    return bad


# ------------------------------------------------------------------ skillput's rules
def orphan_segments(e1, serve2):
    """skillput's garbage of the segment phase -> (the `seg/` keys instance 1 PUT and the store answered 2xx, begun
    after the last `commit/` PUT instance 1 began, answered or not; that commit's begin, or None where instance 1
    began none). Instance 1's requests are those begun before SERVE2. A commit PUT is begun once the segments it
    names have landed, so no commit of instance 1 names a segment begun after its last commit was; instance 2 names
    its segments anew (a ULID for each, the engine's `new_segment_id`)."""
    one = [r for r in e1 if r['begin'] < serve2]
    last = max((r['begin'] for r in one if r['method'] == 'PUT' and phase_of(r['key']) == 'commit'), default=None)
    keys = sorted({r['key'] for r in one if r['method'] == 'PUT' and r['outcome'] == 'ok'
                   and phase_of(r['key']) == 'seg' and (last is None or r['begin'] > last)})
    return keys, last


def killed_by_the_hook(kill_text, serve_log, instances_text):
    """skillput's restart: -> what shows that instance 1 was not killed by its hook, or that instance 2 is not
    another process that took the device over (kill.tsv, serve.log, instances.tsv)."""
    bad = []
    if kill_text.strip() != 'killed_rc\t137':
        bad.append(f'kill.tsv reads {flat(kill_text)!r}, not killed_rc 137 (the hook\'s SIGKILL)')
    if SKILLPUT_KILLED_BY not in serve_log:
        bad.append(f"instance 1's serve.log lacks '{SKILLPUT_KILLED_BY}'")
    rows = [ln.split('\t') for ln in instances_text.splitlines() if ln.strip()]
    if len(rows) != 2:
        bad.append(f'instances.tsv has {len(rows)} instances, not 2')
    elif rows[0][0] == rows[1][0]:
        bad.append(f'both instances are pid {rows[0][0]}')
    elif rows[1][1:2] != ['taken-over']:
        bad.append(f"instance 2 {'/'.join(rows[1][1:]) or 'says nothing'}, not taken-over")
    return bad


def hook_key(serve_log):
    """The key the hook named in instance 1's serve.log (`... landed (KEY)`), or None."""
    m = re.search(re.escape(SKILLPUT_KILLED_BY) + r' \(([^)\s]+)\)', serve_log)
    return m.group(1) if m else None


def control(name, course, got):
    """-> (verdict, detail) of a control that gave GOT ('caught' or 'same')."""
    want = EXPECTED[name][course]
    allowed = want if isinstance(want, tuple) else (want,)
    return ('ok' if got in allowed else 'FAILED'), f'{got}; EXPECTED {"/".join(allowed)}'


# ------------------------------------------------------------------ senc's rules (S14)
SENC_ZERO = ('auth_failures_frame', 'auth_failures_object', 'auth_failures_superblock', 'auth_failures_hash',
             'refs_replay_refusals_seq', 'refs_replay_refusals_body', 'refs_replay_refusals_head',
             'refs_replay_refusals_rows', 'refs_refused', 'refs_walk_missing', 'accept_refs_refused', 'sb_refused')
# Node B's words of an encrypted volume read with --plain (keyed.rs, ENCRYPTED_WORDS).
ENCRYPTED_WORDS = 'the volume is encrypted: --plain does not read it'
# The bytes uploaded within 1.5 times the data the commits carry, as a fraction. The number is that of design §9's
# criterion 1, the rule is not: criterion 1 is over the blocks ZFS holds allocated (eff_check.py's ratio_window).
STORED_LIMIT = (3, 2)


def figure(status, key):
    """KEY's number in the status, or None."""
    v = status.get(key)
    return int(v) if v is not None and v.isdigit() else None


def not_encrypted(statuses, plain_text, plain_rc):
    """S14: every status of STATUSES ([(label, status)]) says `encryption 1` with a key's id, and node B, told the
    volume is plain, refused it (exit 2) in the words of an encrypted one."""
    bad = []
    for label, st in statuses:
        if st.get('encryption') != '1' or not figure(st, 'key_id'):
            bad.append(f"the status {label}: encryption {st.get('encryption', 'absent')}, key_id "
                       f"{st.get('key_id', 'absent')}")
    if plain_rc != 2 or ENCRYPTED_WORDS not in flat(plain_text):
        bad.append(f'node B clone-of --plain ended {plain_rc}: {flat(plain_text)[:160]}')
    return bad


def auth_failed(status):
    """S14: the counters of an authentication that failed and of a refs version refused, not 0 or not there."""
    return [f"{k} {status.get(k, 'absent')}" for k in SENC_ZERO if status.get(k) != '0']


def mark_behind(before, status):
    """S14: the version of the refs in `refs.mark` on disk after the sweep (refs_seq_mark) is not under the newest one
    accepted before it was asked (refs_seq_high): the sweep read a version at least as new, and writes the mark
    before its first DELETE."""
    high, mark = figure(before, 'refs_seq_high'), figure(status, 'refs_seq_mark')
    if not high or mark is None:
        return [f"refs_seq_high {before.get('refs_seq_high', 'absent')} before the ask, refs_seq_mark "
                f"{status.get('refs_seq_mark', 'absent')} after the sweep"]
    return [f'refs_seq_mark {mark} after the sweep, under refs_seq_high {high} before it'] if mark < high else []


def chain_gaps(head, log, log_rc, maps):
    """The rig's: the log's rows are not the one chain from HEAD (read before them) through `none`, or a map names
    another parent than its row. A log that ended 4 stops at the commit it could not read (Senc.maps_bad's)."""
    if not log:
        return [] if log_rc else ['the log has no row']
    bad = [] if log[0][0] == head else [f"the log begins at {log[0][0][:12]}, head is {(head or 'none')[:12]}"]
    for (h, parent, _, _), older in zip(log, [row[0] for row in log[1:]] + [None]):
        if parent != older and not (older is None and log_rc):
            bad.append(f"{h[:12]}'s parent is {(parent or 'none')[:12]}, the next row {(older or 'none')[:12]}")
    if len({row[0] for row in log}) != len(log):
        bad.append('the log names a commit twice')
    for h, parent, _, _ in log:
        rc, m, _ = maps[h]
        if rc == 0 and m['parent'] != parent:
            bad.append(f"the map of {h[:12]} says parent {(m['parent'] or 'none')[:12]}, the log "
                       f"{(parent or 'none')[:12]}")
    return bad


def maps_wrong(maps):
    """S14: a commit of head's chain that node B could not map (exit 3: not in the bucket; 4: its tree, or its two
    rules), or whose map holds more data than its segments do (eff_check.map_within: its plaintext, stored sealed)."""
    bad = []
    for h, (rc, m, err) in maps.items():
        if rc != 0:
            bad.append(f'map of {h[:12]} ended {rc}: {flat(err)[:160]}')
        else:
            ok, why = eff_check.map_within(h, m)
            bad.extend([] if ok else [why])
    return bad


def lengths_differ(maps, prefix, e1, listed):
    """S14: node B's stored length of each segment a commit introduced is the length the daemon offered in the PUT the
    store answered 2xx (E1), and the listed size (LISTED, E2 before the sweep)."""
    bad = []
    put = {r['key']: r['offered'] for r in e1 if r['method'] == 'PUT' and r['outcome'] == 'ok'}
    for h, (rc, m, _) in maps.items():
        for sid, n in m['segments'] if rc == 0 else []:
            k = f'{prefix}seg/{sid}'
            if put.get(k) != n:
                bad.append(f"seg/{sid} of {h[:12]}: node B {n}, E1 {put.get(k, 'no PUT')}")
            if listed.get(k, (None,))[0] != n:
                bad.append(f"seg/{sid} of {h[:12]}: node B {n}, E2 {listed.get(k, ('not listed',))[0]}")
    return bad


def slices_differ(prefix, after, status):
    """S11's equality on an encrypted volume: after a sweep that kept no segment for its age, the listed segments'
    stored sizes sum to `sweep_last_segment_bytes`, their plaintext to live + dead slice bytes, and none is unsized."""
    live, dead, stored, unsized = (figure(status, f'sweep_last_{k}') for k in (
        'live_slice_bytes', 'dead_slice_bytes', 'segment_bytes', 'unsized_segments'))
    if None in (live, dead, stored, unsized):
        return ['the status lacks a figure of the slices']
    sizes = {k: v[0] for k, v in after.items() if phase_of(k) == 'seg'}
    plain = {k: None if n is None else eff_check.plain_len(n) for k, n in sizes.items()}
    odd = sorted(k for k, n in plain.items() if n is None)
    bad = [f'{k[len(prefix):]} is listed with {sizes[k]} bytes, no sealed segment\'s length' for k in odd[:4]]
    if unsized:
        bad.append(f'sweep_last_unsized_segments {unsized}')
    if odd:
        return bad
    if sum(sizes.values()) != stored:
        bad.append(f'{len(sizes)} segments listed hold {sum(sizes.values())} bytes (E2), sweep_last_segment_bytes {stored}')
    if sum(plain.values()) != live + dead:
        bad.append(f'their plaintext is {sum(plain.values())} bytes, live {live} + dead {dead} = {live + dead}')
    return bad


def uploaded_over(u, carried):
    """S14: U, the stored bytes uploaded, over 1.5 times CARRIED, the plaintext data the commits carry, freed by ZFS
    since or not. Not criterion 1, whose L is what ZFS holds allocated."""
    num, den = STORED_LIMIT
    return [f'{u} bytes uploaded are {u / carried:.3f} times the {carried} bytes of data the commits carry, over '
            f'{num / den}; not criterion 1'] if u * den > carried * num else []


class Senc:
    """S14's evidence of the course senc beside splain's, its premises, pins, INFO lines and controls."""

    def __init__(self, files, prefix, e1, ask, before, status, listed_before, after, ref_ms):
        self.prefix, self.e1, self.before, self.status = prefix, e1, before, status
        self.listed, self.after, self.ref_ms = listed_before, after, ref_ms
        self.plain_text, self.plain_rc = files.text('plain-read.txt'), files.int('plain-read.rc')
        self.head = read_refs(files.text('refs-maps.txt')).get('head')
        self.log, self.log_rc = eff_check.parse_log(files.text('maps-log.tsv').splitlines()), files.int('maps-log.rc')
        self.log_err = files.text('maps-log.err')
        self.maps = {}
        for h, _, _, _ in self.log:
            rc = files.int(f'maps/{h}.rc')
            m = eff_check.parse_map(files.text(f'maps/{h}.tsv')) if rc == 0 else None
            if m:
                eff_check.map_labelled(h, m, True)
            self.maps[h] = (rc, m, files.text(f'maps/{h}.err'))
        ups = [r for r in e1 if r['method'] in WRITES and r['begin'] < ask]
        self.uploaded = sum(r['offered'] for r in ups)
        self.crypto = sum(eff_check.crypto_bytes(r['key'], prefix, r['offered']) for r in ups)
        self.maps_bad = ([f'node B log ended {self.log_rc}: {flat(self.log_err)[:160]}'] if self.log_rc else []) \
            + maps_wrong(self.maps)
        self.mapped = [h for h, (rc, _, _) in self.maps.items() if rc == 0]
        # The plaintext data the commits carry, None where pin_maps fails: a part of the chain, or a count its map does not bear out, is no
        # figure to hold the uploaded bytes against.
        self.carried = None if self.maps_bad else sum(m['map_data'] for _, m, _ in self.maps.values())

    def premises(self, premise, accepted):
        premise('premise_chain', chain_gaps(self.head, self.log, self.log_rc, self.maps),
                f'the {len(self.log)} commits mapped are the chain from head, each the parent of the one before it')
        if self.carried is not None:
            premise('premise_carried', [] if self.carried > 0 else
                    [f'the {len(self.maps)} commits of head\'s chain hold no data by their maps: nothing to '
                     'judge by'],
                    f'{len(self.maps)} commits on head\'s chain before the sweep, {self.carried} plaintext bytes by '
                    'their maps')
        if accepted:
            segs = {k: v for k, v in self.after.items() if phase_of(k) == 'seg'}
            premise('premise_segments_old', quiet_after(segs, self.ref_ms, ''),
                    f'the {len(segs)} segments listed after the sweep are older than its reference less 16 s: none was '
                    'kept for its age')

    def pins(self, holds, accepted, out):
        no = [] if accepted else ['no status of the sweep']
        holds('pin_encrypted', no or self.check_encrypted(), 'server', 'S14: the status says encryption 1 and a key '
              'before and after the sweep, and node B refuses the volume read as plain')
        holds('pin_auth', no or auth_failed(self.status), 'server',
              'S14: no authentication failed and no refs version was refused, the sweep\'s included')
        holds('pin_mark', no or mark_behind(self.before, self.status), 'server',
              f"S14: refs.mark on disk after the sweep at seq {self.status.get('refs_seq_mark')}, not under the "
              f"{self.before.get('refs_seq_high')} accepted before it")
        holds('pin_maps', self.maps_bad, 'server',
              f'S14: node B maps the {len(self.maps)} commits, each within the plaintext of its segments')
        if self.mapped:
            holds('pin_stored_lengths', lengths_differ(self.maps, self.prefix, self.e1, self.listed), 'server',
                  f"S14: the {sum(len(self.maps[h][1]['segments']) for h in self.mapped)} segments' stored lengths by "
                  'node B are the PUTs\' (E1) and the listing\'s (E2)')
        else:
            out.put('pin_stored_lengths', 'NOT JUDGED', 'server', 'no commit has a map (pin_maps)')
        holds('pin_slices', no or slices_differ(self.prefix, self.after, self.status), 'server',
              "S11 sealed: the segments' stored sizes (E2) are sweep_last_segment_bytes, their plaintext live + dead")
        if self.carried is None:
            out.put('pin_uploaded', 'NOT JUDGED', 'server', 'no data carried to hold the uploaded bytes against (pin_maps)')
            return
        holds('pin_uploaded', uploaded_over(self.uploaded, self.carried or 1), 'server',
              f'S14: {self.uploaded} stored bytes uploaded before the sweep (E1, every PUT, node and refs object) are '
              f'{self.uploaded / (self.carried or 1):.3f} times the {self.carried} bytes of plaintext data '
              'the commits carry, at most 1.5; not criterion 1, whose L is what ZFS holds allocated')

    def check_encrypted(self):
        return not_encrypted([('before the sweep', self.before), ('after it', self.status)], self.plain_text,
                             self.plain_rc)

    def info(self, out):
        plain = self.uploaded - self.crypto
        out.put('senc_uploaded_plain', 'INFO', 'server',
                f'the plaintext-based figure beside pin_uploaded, not judged: {plain} bytes less the encryption\'s '
                f"{self.crypto}, {f'{plain / self.carried:.3f} times the data the commits carry' if self.carried else 'no ratio'}; "
                f"put_bytes_crypto {self.before.get('put_bytes_crypto', '-')} before the ask")
        kept, stored = figure(self.status, 'sweep_last_live_slice_bytes'), figure(self.status, 'sweep_last_segment_bytes')
        out.put('senc_store', 'INFO', 'server', f'left after the sweep: segments {stored} stored, live slices {kept} '
                f"plaintext, {f'{stored / kept:.3f} times' if kept and stored is not None else 'no ratio'}")

    def controls(self):
        """Each rule on the run's evidence with one thing falsified; None where the run left nothing to falsify."""
        st = self.status
        after = sum(v[0] or 0 for k, v in self.after.items() if phase_of(k) == 'seg')
        num, den = STORED_LIMIT
        got = {
            # A volume made plain: the status and node B's --plain read say so.
            'ctl_plain': not_encrypted([('after it', dict(st, encryption='0', key_id='0'))], 'head\t0\t1', 0),
            # A refs object that did not authenticate at the sweep's check.
            'ctl_auth': auth_failed(dict(st, auth_failures_object='1')),
            # No refs.mark on disk.
            'ctl_mark': mark_behind(self.before, dict(st, refs_seq_mark='0')),
            'ctl_map_short': None,
            'ctl_stored_length': None,
            # The dead slices taken from the stored sizes, as the plant P19 (STORED_SIZES) takes them.
            'ctl_stored_sizes': slices_differ(self.prefix, self.after, dict(
                st, sweep_last_dead_slice_bytes=str(after - (figure(st, 'sweep_last_live_slice_bytes') or 0)))),
            'ctl_uploaded': uploaded_over(self.carried * num // den + 1, self.carried) if self.carried else None,
        }
        h = next((x for x in self.mapped if self.maps[x][1]['segments'] and self.maps[x][1]['map_data']), None)
        if h is not None:
            rc, m, err = self.maps[h]
            # One segment that is a tag short of the data the map reaches.
            short = max(m['map_data'] - eff_check.TAG, 1)
            less = dict(m, segments=[(m['segments'][0][0], short)], seg_bytes=short)
            got['ctl_map_short'] = maps_wrong({h: (rc, less, err)})
            # The daemon's PUT of a segment without its tags.
            sid, n = m['segments'][0]
            e1 = [dict(r, offered=eff_check.plain_len(n) or 0) if r['key'] == f'{self.prefix}seg/{sid}' else r
                  for r in self.e1]
            got['ctl_stored_length'] = lengths_differ({h: (rc, m, err)}, self.prefix, e1, self.listed)
        return got


# ------------------------------------------------------------------ main
class Lines:
    def __init__(self, name):
        self.name = name
        self.lines = []
        self.rc = 0

    def put(self, key, verdict, rests, detail):
        self.lines.append(f'{key}\t{verdict}\t{flat(f"[{rests}] {detail}")}')
        print(f'{self.name}: {key}: {verdict}: [{rests}] {flat(detail)}', flush=True)


class Files:
    """A recording's files, read by name: one that is not there is the rig's error."""

    def __init__(self, rdir):
        self.rdir = rdir

    def text(self, fn):
        p = os.path.join(self.rdir, fn)
        if not os.path.exists(p):
            raise RigError(f'no {fn}')
        with open(p, errors='replace') as f:
            return f.read()

    def int(self, fn):
        v = self.text(fn).strip()
        if not v.lstrip('-').isdigit():
            raise RigError(f'{fn} reads {v[:40]!r}, not a number')
        return int(v)


def judge(name, rdir):
    """-> (lines, rc) for the course NAME recorded in RDIR."""
    out = Lines(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a sweep course: {name}')
        JUDGES[name](out, Files(rdir))
    except (RigError, nodeb_check.RigError, eff_check.RigError) as e:
        out.put('rig_error', 'ERROR', 'rig', str(e))
        out.rc = 2
    except Exception as e:  # noqa: BLE001 -- anything else is the rig's too, not a verdict
        out.put('rig_error', 'ERROR', 'rig', f'{type(e).__name__}: {e}')
        out.rc = 2
    return out.lines, out.rc


def judge_srestart(out, files):
    """S0: srestart's lines into OUT."""
    name = 'srestart'
    text_of, int_of = files.text, files.int
    prefix = text_of('prefix.txt').strip()
    refs_key = f'{prefix}refs'
    e1 = read_put_log(text_of('proxy/put-log.tsv'))
    serve2 = int_of('serve2-begin-ns.txt')
    tries = read_tries(text_of('sweep-tries.tsv'))
    if not tries:
        raise RigError('no sweep was asked (sweep-tries.tsv is empty)')
    k, ask, answer, quiet = tries[-1]
    accepted = answer == 'accepted'
    status = read_status(text_of(f'sweep-{k}-status.txt')) if accepted else {}
    before = read_status(text_of(f'sweep-{k}-before.txt'))
    after = read_objects(text_of(f'sweep-{k}-objects.tsv')) if accepted else {}
    rest = read_objects(text_of('objects-rest.tsv'))
    exact_text, exact_rc = text_of('fsck-exact.txt'), int_of('fsck-exact.rc')
    fsck_text, fsck_rc = text_of('fsck.txt'), int_of('fsck.rc')
    rd_before, rd_rest = text_of(f'sweep-{k}-readers.txt'), text_of('rows-reader-rest.txt')
    h_sweep, h_rest = head_of(text_of('row-after-sweep.txt')), head_of(text_of('row-rest.txt'))
    ref = status.get('sweep_last_reference_ms', '')
    ref_ms = int(ref) if ref.isdigit() else ref

    # The premises.
    premises = []

    def premise(key, bad, good):
        premises.append(key)
        if bad:
            out.put(key, 'ERROR', 'rig', '; '.join(bad))
            out.rc = 2
        else:
            out.put(key, 'ok', 'rig', good)

    c1 = commits(e1, None, serve2)
    premise('premise_garbage', [] if len(c1) >= GARBAGE_MIN else
            [f'instance 1 committed {len(c1)} cuts, not at least {GARBAGE_MIN}: nothing beyond head and '
             "head's parent to collect, the question is not asked"],
            f'instance 1 committed {len(c1)} cuts (E1): the restart has commits beyond head and its parent')
    premise('premise_sweep_on', [] if before.get('sweep_sweeping') == '1' else
            [f"sweep_sweeping {before.get('sweep_sweeping', 'absent')}: the second instance does not sweep"],
            'the second instance sweeps (sweep_sweeping 1)')
    premise('premise_quiet_before', quiet_before(e1, refs_key, ask),
            'no PUT or POST but of refs in the 35 s before the judged ask (E1)')
    if answer == 'accepted':
        premise('premise_quiet_after', quiet_after(after, ref_ms, refs_key),
                f'every key but refs older than the reference {ref_ms} less 16 s (E2 after the sweep)')
        premise('premise_no_publish', publish_pending(status),
                f"no publish pending (publish_pending {status.get('publish_pending', 'absent')})")
    premise('premise_window', window(e1, serve2, ask),
            f'the second instance committed {len(commits(e1, serve2, ask))} cuts before the ask, at most '
            f'{WINDOW_MAX}: its known window holds head and head\'s parent at most')
    premise('premise_no_reader', [f'reader row {r}' for r in readers(rd_before, rd_rest)],
            'no reader row before the judged sweep nor at rest')
    premise('premise_no_cut_after', cut_after(e1, ask, h_sweep, h_rest),
            f'no commit PUT after the ask, head {h_rest} after the sweep and at rest')
    judged = out.rc == 0

    # The pins.
    def holds(key, bad, rests, good):
        if not judged:
            out.put(key, 'NOT JUDGED', rests, f"a premise failed; it saw: {'; '.join(bad) if bad else good}")
        elif bad:
            out.rc = max(out.rc, 1)
            out.put(key, 'FAILED', rests, '; '.join(bad))
        else:
            out.put(key, 'ok', rests, good)

    stops = [f'instance {i}: {text_of(f"stop-{i}.txt").strip()}' for i in (1, 2)
             if text_of(f'stop-{i}.txt').strip() != '0']
    holds('pin_stops', stops, 'server', 'both instances ended 0 on SIGTERM')
    holds('pin_sweep_accepted', [] if answer == 'accepted' else [f'answered {answer!r}'], 'server',
          f'skyzfsd sweep --force answered accepted (try {k})')
    done = [] if (status.get('sweep_last_ended') == 'done' and status.get('sweep_last_why') == 'forced') else \
        [f"sweep_last_why {status.get('sweep_last_why', 'absent')}, sweep_last_ended "
         f"{status.get('sweep_last_ended', 'absent')}"]
    holds('pin_sweep_done', done, 'server', 'the judged sweep was forced and ended done (E5)')
    exact = judge_exact(exact_text, exact_rc)
    holds('pin_exact', exact, 'server',
          'fsck --exact at rest: no extra and no missing key (E3, the same mark as the sweep\'s)')
    holds('pin_fsck', judge_exact(fsck_text, fsck_rc), 'server', 'fsck at rest: every ref\'s closure is there')

    # The answer to S0's question, either way.
    if not judged:
        why = ', '.join(p for p in premises if any(ln.startswith(f'{p}\tERROR') for ln in out.lines))
        ans = (f'not answered: {why} failed, so fsck --exact\'s '
               f"{'clean' if not exact else 'findings (' + '; '.join(exact) + ')'} is recorded and not judged")
    elif not exact:
        ans = ('exact: after a restart (the known window empty) a forced sweep at rest left exactly the closure '
               "of the refs and head's parent. The final account of the soak (plan §4) can be judged exact "
               'after a restart, as S0 pins')
    else:
        extra = [ln for ln in exact_text.splitlines() if ln.startswith('extra\t')]
        missing = [ln for ln in exact_text.splitlines() if ln.startswith('missing\t')]
        parts = []
        if extra:
            parts.append(f'{len(extra)} extra: the restart\'s sweep kept keys no root reaches with every '
                         'premise met, so the sweep keeps more than the roots of plan §2 (a root the plan does '
                         'not know, or a key the mark does not list); the final account cannot be judged exact '
                         'on this daemon and is reopened with the lead, not loosened (plan §5)')
        if missing:
            parts.append(f'{len(missing)} missing: the sweep deleted what a root reaches, or left a commit '
                         'not whole: a loss, the worse answer')
        ans = 'not exact: ' + '; '.join(parts or exact)
    out.put('s0_answer', 'INFO', 'server', ans)
    c2 = commits(e1, serve2)
    out.put('s0_cut_came', 'INFO', 'server',
            f'the second instance committed {len(c2)} cut(s) (E1), {len(commits(e1, serve2, ask))} before the '
            f"judged ask; status sweeps {status.get('sweeps', '-')} (of which this the try {k})")
    dels = {p: 0 for p in PHASES}
    for r in e1:
        if r['method'] == 'DELETE' and r['begin'] >= ask and phase_of(r['key']):
            dels[phase_of(r['key'])] += 1
    out.put('s0_deleted', 'INFO', 'server', 'E1 DELETEs of the judged sweep / E5: ' + ', '.join(
        f"{p} {dels[p]}/{status.get(f'sweep_last_deleted_{p}', '-')}" for p in PHASES))
    out.put('s0_sweep', 'INFO', 'server', ', '.join(f"{x} {status.get(f'sweep_last_{x}', '-')}" for x in (
        'reference_ms', 'roots', 'young', 'took_ms', 'live_slice_bytes', 'dead_slice_bytes', 'segment_bytes',
        'unsized_segments', 'stray', 'given_up')))
    out.put('s0_tries', 'INFO', 'rig', ' | '.join(f'try {t}: {a}, quiet after {q}' for t, _, a, q in tries))
    live = {}
    for r in e1:
        if r['outcome'] != 'ok' or r['key'] in ('-', refs_key):
            continue
        if r['method'] in WRITES:
            live[r['key']] = True
        elif r['method'] == 'DELETE':
            live[r['key']] = False
    put_live = {k for k, v in live.items() if v}
    listed = set(rest) - {refs_key}
    out.put('s0_e1_e2', 'INFO', 'server',
            f'E2 at rest {len(listed)} keys but refs, E1 put and not deleted {len(put_live)}; in E2 only: '
            f'{sorted(listed - put_live)[:4]}; in E1 only: {sorted(put_live - listed)[:4]}')

    # The controls: each rule on the run's evidence with one thing falsified.
    planted = f'{prefix}{PLANTED}'
    some = sorted(k for k in rest if k != refs_key)
    lines = [ln for ln in exact_text.splitlines() if ln.strip() and not ln.startswith('fsck\t')]
    got = {
        'ctl_extra': judge_exact('\n'.join(lines + [f'extra\t{planted}', 'fsck\tmissing\t0\textra\t1']), exact_rc),
        'ctl_missing': judge_exact('\n'.join(lines + [f"missing\t{some[0] if some else planted}",
                                                      'fsck\tmissing\t1\textra\t0']), exact_rc),
        'ctl_young': quiet_after({**after, planted: (1, ref_ms - 10_000 if isinstance(ref_ms, int) else 0)},
                                 ref_ms, refs_key),
        'ctl_busy': quiet_before(e1 + [{'seq': 0, 'begin': ask - 11 * 10**9, 'end': ask - 10 * 10**9,
                                        'method': 'PUT', 'key': f'{prefix}seg/ctl', 'status': '200',
                                        'outcome': 'ok'}], refs_key, ask),
        'ctl_window': window(e1 + [{'seq': 0, 'begin': serve2 + i, 'end': serve2 + i, 'method': 'PUT',
                                    'key': f'{prefix}commit/ctl{i}', 'status': '200', 'outcome': 'ok'}
                                   for i in range(1, 4)], serve2, ask),
        'ctl_cut_after': cut_after(e1 + [{'seq': 0, 'begin': ask + 1, 'end': ask + 2, 'method': 'PUT',
                                          'key': f'{prefix}commit/ctl', 'status': '200', 'outcome': 'ok'}],
                                   ask, h_sweep, h_rest),
        'ctl_reader': readers(rd_before + f'\nmeta\t{READER_PREFIX}nodeb-ctl\t48\t{"0" * 64}\n', rd_rest),
        'ctl_pending': publish_pending(dict(status, publish_pending='1')),
    }
    pkey = text_of('planted-key.txt').strip()
    if pkey != f'{prefix}rig/planted-extra':
        raise RigError(f'planted-key.txt names {pkey!r}, not a key under the volume\'s prefix')
    if int_of('planted-put.rc') != 0:
        raise RigError(f"the rig could not PUT its planted key: {flat(text_of('planted-put.txt'))[:200]}")
    p_text, p_rc = text_of('fsck-exact-planted.txt'), int_of('fsck-exact-planted.rc')
    if p_rc == 2:
        raise RigError('node B\'s fsck --exact with the planted key ended with its own error (2)')
    # The real plant is caught only where fsck --exact names exactly
    # it more and the exact rule then fails.
    unseen = plant_seen(exact_text, p_text, p_rc, pkey)
    caught = {c: bool(got[c]) for c in got}
    caught['ctl_store_extra'] = not unseen and bool(judge_exact(p_text, p_rc))
    got['ctl_store_extra'] = ['not seen: ' + '; '.join(unseen)] if unseen else judge_exact(p_text, p_rc)
    for c in CONTROLS:
        verdict, detail = control(c, name, 'caught' if caught[c] else 'same')
        if verdict != 'ok':
            out.rc = max(out.rc, 1)
        out.put(c, verdict, 'check', f"{detail}: {'; '.join(got[c])[:200] if got[c] else 'nothing found'}")


def nodeb_reads(rdir, vol, snap, sums):
    """E4: node B's whole read of snap/SNAP and of head, each imported and mounted at POOL@SNAP and its files held
    against SUMS (SNAP's manifest), then every copy of every block (nodeb_check.NodeB's stages up to `copies`)."""
    nb = nodeb_check.NodeB(rdir, None)
    return [(ref, nb.verify(vol, ref, snap, sums, damaged=False)) for ref in (f'snap/{snap}', 'head')]


def e4_pins(out, files, course, snap, holds, published):
    """E4 as pins through HOLDS: node B's whole reads of snap/SNAP and head (nodeb_reads), against SNAP's manifest
    as published.tsv names it; NOT JUDGED where SNAP was not PUBLISHED."""
    if not published:
        for ref_ in (f'snap/{snap}', 'head'):
            out.put(f"pin_nodeb_{ref_.replace('/', '_')}", 'NOT JUDGED', 'kernel and server',
                    f'not read: {snap} was not published')
        return
    req = None
    for line in files.text('published.tsv').splitlines():
        f = line.split('\t')
        if len(f) == 7 and f[0] == snap:
            req = f
    if req is None:
        raise RigError(f'no request of {snap} in published.tsv')
    with open(req[5], errors='replace') as fh:
        sums = nodeb_check.read_sums(fh.read())
    if not sums:
        raise RigError(f'the manifest of {snap} lists no file')
    for ref_, seen in nodeb_reads(files.rdir, f'cut-{course}', snap, sums):
        failed = seen.failed()
        holds(f"pin_nodeb_{ref_.replace('/', '_')}", [f'node B failed at {failed}: {seen.text()}'] if failed
              else [], 'kernel and server', f'S2 (E4), {ref_} at {snap}: {seen.text()}')


def judge_splain(out, files, name='splain'):
    """S1 and S2: splain's lines into OUT. As NAME senc, the same acts on an encrypted volume, S14's lines too."""
    text_of, int_of = files.text, files.int
    prefix = text_of('prefix.txt').strip()
    e1 = read_put_log(text_of('proxy/put-log.tsv'))
    ends = {}
    for line in text_of('ends.tsv').splitlines():
        label, _, answer = line.partition('\t')
        if label:
            ends[label] = answer
    tries = read_tries(text_of('sweep-tries.tsv'))
    if len(tries) != 1:
        raise RigError(f'{name} asks one sweep; sweep-tries.tsv has {len(tries)} lines')
    k, ask, answer, _ = tries[0]
    accepted = answer == 'accepted'
    status = read_status(text_of(f'sweep-{k}-status.txt')) if accepted else {}
    before = read_status(text_of(f'sweep-{k}-before.txt'))
    listed_before = read_objects(text_of(f'sweep-{k}-objects-before.tsv'))
    after = read_objects(text_of(f'sweep-{k}-objects.tsv')) if accepted else {}
    rest = read_objects(text_of('objects-rest.tsv'))
    refs_sweep, refs_rest = read_refs(text_of('refs-after-sweep.txt')), read_refs(text_of('refs-rest.txt'))
    fsck_text, fsck_rc, exact_text = text_of('fsck.txt'), int_of('fsck.rc'), text_of('fsck-exact.txt')
    ref = status.get('sweep_last_reference_ms', '')
    ref_ms = int(ref) if ref.isdigit() else ref

    # The premises.
    def premise(key, bad, good):
        if bad:
            out.put(key, 'ERROR', 'rig', '; '.join(bad))
            out.rc = 2
        else:
            out.put(key, 'ok', 'rig', good)

    snaps, bad = {}, []
    for t, want in ((SPLAIN_GONE, 'done commit='), (SPLAIN_KEPT, 'done commit='), (f'{SPLAIN_GONE}-retire', 'retired')):
        got = ends.get(t)
        if got is None or not got.startswith(want):
            bad.append(f'{t} answered {got!r}, not {want}')
    for t in (SPLAIN_GONE, SPLAIN_KEPT):
        commit, snap_id = snap_id_of(text_of(f'{t}-row.txt'))
        done = ends.get(t, '')[len('done commit='):] if ends.get(t, '').startswith('done commit=') else None
        if snap_id is None or commit is None:
            bad.append(f"{t}'s row before the retire names no commit and SnapId")
        elif done is not None and commit != done:
            bad.append(f"{t}'s row names {commit[:12]}, its publish {done[:12]}")
        snaps[t] = snap_id
    premise('premise_published', bad, f'{SPLAIN_GONE} and {SPLAIN_KEPT} published, rows read with their SnapIds '
            f'({snaps.get(SPLAIN_GONE)}, {snaps.get(SPLAIN_KEPT)}), {SPLAIN_GONE} retired')
    gone = snap_keys(prefix, snaps[SPLAIN_GONE]) if snaps.get(SPLAIN_GONE) else []
    there = snap_keys(prefix, snaps[SPLAIN_KEPT]) if snaps.get(SPLAIN_KEPT) else []
    premise('premise_sweep_on', [] if before.get('sweep_sweeping') == '1' else
            [f"sweep_sweeping {before.get('sweep_sweeping', 'absent')}: the serve does not sweep"],
            'the serve sweeps (sweep_sweeping 1)')
    early = [f"DELETE {r['key']} seq {r['seq']}, {(ask - r['begin']) / 1e9:.1f} s before the ask"
             for r in e1 if r['method'] == 'DELETE' and r['begin'] < ask]
    ended = sum(int(before.get(f'sweeps_{x}', '0') or 0) for x in ('done', 'given_up', 'refused', 'failed'))
    premise('premise_one_sweep', early[:4] + ([f'{ended} sweep(s) ended before the ask'] if ended else []),
            'no DELETE before the ask and no sweep ended before it: E1\'s DELETEs are the judged sweep\'s')
    premise('premise_listed_before', [f'{k} not listed before the sweep' for k in gone + there if k not in listed_before]
            or ([] if gone and there else ['no SnapId to name the keys by']),
            f'the keys of {SPLAIN_GONE} and {SPLAIN_KEPT} listed before the sweep (E2)')
    if accepted:
        if not isinstance(ref_ms, int):
            young = [f'sweep_last_reference_ms is {ref_ms!r}, not a time']
        else:
            young = [f'{k} put {(ref_ms - listed_before[k][1]) / 1000:.1f} s before the reference'
                     for k in gone if k in listed_before and (listed_before[k][1] is None
                                                              or listed_before[k][1] >= ref_ms - QUIET_AFTER_MS)]
        premise('premise_t1_old', young, f'the keys of {SPLAIN_GONE} older than the reference {ref_ms} less 16 s: '
                'the sweep\'s age margin keeps neither')
    senc = Senc(files, prefix, e1, ask, before, status, listed_before, after, ref_ms) if name == 'senc' else None
    if senc:
        senc.premises(premise, accepted)
    judged = out.rc == 0

    def holds(key, bad, rests, good):
        if not judged:
            out.put(key, 'NOT JUDGED', rests, f"a premise failed; it saw: {'; '.join(bad) if bad else good}")
        elif bad:
            out.rc = max(out.rc, 1)
            out.put(key, 'FAILED', rests, '; '.join(bad))
        else:
            out.put(key, 'ok', rests, good)

    stop = text_of('stop-1.txt').strip()
    holds('pin_stops', [] if stop == '0' else [f'the serve: {stop}'], 'server', 'the serve ended 0 on SIGTERM')
    holds('pin_sweep_accepted', [] if accepted else [f'answered {answer!r}'], 'server',
          'skyzfsd sweep --force answered accepted')
    done = [] if (status.get('sweep_last_ended') == 'done' and status.get('sweep_last_why') == 'forced'
                  and status.get('sweep_last_given_up') == '0') else \
        [f"sweep_last_why {status.get('sweep_last_why', 'absent')}, sweep_last_ended "
         f"{status.get('sweep_last_ended', 'absent')}, sweep_last_given_up {status.get('sweep_last_given_up', 'absent')}"]
    holds('pin_sweep_done', done, 'server', 'the sweep was forced and ended done, no DELETE given up (E5)')
    listings = [('after the sweep', after), ('at rest', rest)]
    holds('pin_t1_collected', collected(gone, listings, e1, ask), 'server',
          f"S1: {SPLAIN_GONE}'s snap/ and skyzfs/manifest/ keys DELETEd by the sweep (E1) and gone (E2)")
    holds('pin_t2_kept', kept(there, listings, e1), 'server',
          f"S1: {SPLAIN_KEPT}'s keys listed after the sweep and at rest (E2), never DELETEd (E1)")
    holds('pin_counts', counts_differ(e1, ask, status) if accepted else ['no status of the sweep'], 'server',
          "S1: E5's deleted counts by phase are E1's")
    ref_maps = [('after the sweep', refs_sweep), ('at rest', refs_rest)]
    holds('pin_closure', closure_touched(prefix, ref_maps, rest, e1), 'server',
          f"S2: no DELETE of a live ref's commit (E1), each listed at rest (E2): "
          f"{', '.join(sorted(set(refs_sweep) | set(refs_rest)))}")
    holds('pin_not_put_again', put_again(e1, ask), 'server',
          'S2: no key the sweep DELETEd is PUT again after its DELETE (E1)')
    holds('pin_fsck', fsck_missing(fsck_text, fsck_rc, exact_text), 'server',
          'S2: fsck at rest clean, fsck --exact names nothing missing (E3, the same mark as the sweep\'s)')
    e4_pins(out, files, name, SPLAIN_KEPT, holds,
            not any(ln.startswith('premise_published\tERROR') for ln in out.lines))
    if senc:
        senc.pins(holds, accepted, out)
        senc.info(out)

    per, odd = deleted_by_phase(e1, ask)
    out.put(f'{name}_deleted', 'INFO', 'server', 'E1 DELETEs of the sweep / E5: ' + ', '.join(
        f"{p} {per[p]}/{status.get(f'sweep_last_deleted_{p}', '-')}" for p in PHASES)
        + (f'; outside the phases: {odd[:4]}' if odd else '')
        + f'; {name}\'s garbage has no segment: the segment phase is pinned by skillput (pin_seg_collected, and '
        'pin_counts with the segment phase not 0)')
    extra = [ln for ln in exact_text.splitlines() if ln.startswith('extra\t')]
    out.put(f'{name}_exact', 'INFO', 'server', f'fsck --exact at rest: {len(extra)} extra (a commit the known window '
            f"kept is one): {', '.join(ln.split(chr(9), 1)[1][len(prefix):] for ln in extra[:4])}")
    out.put(f'{name}_sweep', 'INFO', 'server', ', '.join(f"{x} {status.get(f'sweep_last_{x}', '-')}" for x in (
        'reference_ms', 'roots', 'young', 'took_ms', 'live_slice_bytes', 'dead_slice_bytes', 'segment_bytes',
        'stray', 'given_up')))

    # The controls: each rule on the run's evidence with one thing falsified.
    head_commit = refs_rest.get('head') or refs_sweep.get('head') or '0' * 64
    head_key = f'{prefix}commit/{head_commit}'
    kept_e1 = [r for r in e1 if not (r['method'] == 'DELETE' and r['key'] in gone)]
    got = {
        # The listing from before the sweep given as the one after and at rest.
        'ctl_keep_all': collected(gone, [('after the sweep', listed_before), ('at rest', listed_before)], e1, ask),
        # t1's two keys kept, as MANIFESTS_BY_NAME would keep them, and the
        # rest of the evidence as such a daemon leaves it.
        'ctl_manifest_by_name': collected(
            gone, [('after the sweep', {**after, **{k: listed_before.get(k, (1, 0)) for k in gone}}),
                   ('at rest', {**rest, **{k: listed_before.get(k, (1, 0)) for k in gone}})], kept_e1, ask),
        # Head's commit gone from E2, and its DELETE in E1.
        'ctl_missing': closure_touched(prefix, ref_maps, {k_: v for k_, v in rest.items() if k_ != head_key},
                                       e1 + [{'seq': 0, 'begin': ask + 1, 'end': ask + 2, 'method': 'DELETE',
                                              'key': head_key, 'status': '204', 'outcome': 'ok'}]),
    }
    if senc:
        got.update(senc.controls())
    for c in COURSE_CONTROLS[name]:
        if got[c] is None:
            out.put(c, 'NOT JUDGED', 'check', 'the run left nothing to falsify (pin_maps, or a premise)')
            continue
        verdict, detail = control(c, name, 'caught' if got[c] else 'same')
        if verdict != 'ok':
            out.rc = max(out.rc, 1)
        out.put(c, verdict, 'check', f"{detail}: {'; '.join(got[c])[:200] if got[c] else 'nothing found'}")


def judge_skillput(out, files):
    """S1's segment phase (and S2): skillput's lines into OUT."""
    name = 'skillput'
    text_of, int_of = files.text, files.int
    prefix = text_of('prefix.txt').strip()
    e1 = read_put_log(text_of('proxy/put-log.tsv'))
    serve2 = int_of('serve2-begin-ns.txt')
    ends = {}
    for line in text_of('ends.tsv').splitlines():
        label, _, answer = line.partition('\t')
        if label:
            ends[label] = answer
    serve_log = text_of('serve.log')
    tries = read_tries(text_of('sweep-tries.tsv'))
    if len(tries) != 1:
        raise RigError(f'skillput asks one sweep; sweep-tries.tsv has {len(tries)} lines')
    k, ask, answer, _ = tries[0]
    if ask < serve2:
        raise RigError('the sweep was asked before instance 2 began (sweep-tries.tsv, serve2-begin-ns.txt)')
    accepted = answer == 'accepted'
    status = read_status(text_of(f'sweep-{k}-status.txt')) if accepted else {}
    before = read_status(text_of(f'sweep-{k}-before.txt'))
    listed_before = read_objects(text_of(f'sweep-{k}-objects-before.tsv'))
    after = read_objects(text_of(f'sweep-{k}-objects.tsv')) if accepted else {}
    rest = read_objects(text_of('objects-rest.tsv'))
    refs_sweep, refs_rest = read_refs(text_of('refs-after-sweep.txt')), read_refs(text_of('refs-rest.txt'))
    fsck_text, fsck_rc, exact_text = text_of('fsck.txt'), int_of('fsck.rc'), text_of('fsck-exact.txt')
    ref = status.get('sweep_last_reference_ms', '')
    ref_ms = int(ref) if ref.isdigit() else ref
    orphans, last_commit = orphan_segments(e1, serve2)

    def premise(key, bad, good):
        if bad:
            out.put(key, 'ERROR', 'rig', '; '.join(bad))
            out.rc = 2
        else:
            out.put(key, 'ok', 'rig', good)

    premise('premise_restart', killed_by_the_hook(text_of('kill.tsv'), serve_log, text_of('instances.tsv')),
            "instance 1 killed by its hook after its fifth segment PUT landed (killed_rc 137), instance 2 another "
            "process that took the device over: its known window began empty")
    since = 'its last commit PUT began' if last_commit is not None else 'the start (it began no commit PUT)'
    premise('premise_orphans', [] if orphans else
            [f'instance 1 PUT no segment, answered 2xx, after {since} (E1): the segment phase has no garbage, '
             'the question is not asked'],
            f'instance 1 PUT {len(orphans)} segment(s), answered 2xx, after {since} (E1)')
    done = ends.get(SKILLPUT_SNAP, '')
    premise('premise_published', [] if done.startswith('done commit=') else
            [f"{SKILLPUT_SNAP} answered {ends.get(SKILLPUT_SNAP)!r}, not done"],
            f'{SKILLPUT_SNAP} published by instance 2 ({flat(done)})')
    premise('premise_sweep_on', [] if before.get('sweep_sweeping') == '1' else
            [f"sweep_sweeping {before.get('sweep_sweeping', 'absent')}: instance 2 does not sweep"],
            'instance 2 sweeps (sweep_sweeping 1)')
    early = [f"DELETE {r['key']} seq {r['seq']}, {(ask - r['begin']) / 1e9:.1f} s before the ask"
             for r in e1 if r['method'] == 'DELETE' and r['begin'] < ask]
    ended = sum(int(before.get(f'sweeps_{x}', '0') or 0) for x in ('done', 'given_up', 'refused', 'failed'))
    premise('premise_one_sweep', early[:4] + ([f'{ended} sweep(s) ended before the ask'] if ended else []),
            'no DELETE before the ask and no sweep ended before it: E1\'s DELETEs are the judged sweep\'s')
    premise('premise_listed_before', [f'{x} not listed before the sweep' for x in orphans if x not in listed_before],
            f'the {len(orphans)} orphan segment(s) listed before the sweep (E2)')
    if accepted:
        if not isinstance(ref_ms, int):
            young = [f'sweep_last_reference_ms is {ref_ms!r}, not a time']
        else:
            young = [f'{x} put {(ref_ms - listed_before[x][1]) / 1000:.1f} s before the reference'
                     for x in orphans if x in listed_before and (listed_before[x][1] is None
                                                                 or listed_before[x][1] >= ref_ms - QUIET_AFTER_MS)]
        premise('premise_orphans_old', young, f'the orphan segments older than the reference {ref_ms} less 16 s: '
                'the sweep\'s age margin keeps none')
    judged = out.rc == 0

    def holds(key, bad, rests, good):
        if not judged:
            out.put(key, 'NOT JUDGED', rests, f"a premise failed; it saw: {'; '.join(bad) if bad else good}")
        elif bad:
            out.rc = max(out.rc, 1)
            out.put(key, 'FAILED', rests, '; '.join(bad))
        else:
            out.put(key, 'ok', rests, good)

    stop = text_of('stop-2.txt').strip()
    holds('pin_stops', [] if stop == '0' else [f'instance 2: {stop}'], 'server', 'instance 2 ended 0 on SIGTERM')
    holds('pin_sweep_accepted', [] if accepted else [f'answered {answer!r}'], 'server',
          'skyzfsd sweep --force answered accepted')
    sweep_done = [] if (status.get('sweep_last_ended') == 'done' and status.get('sweep_last_why') == 'forced'
                        and status.get('sweep_last_given_up') == '0') else \
        [f"sweep_last_why {status.get('sweep_last_why', 'absent')}, sweep_last_ended "
         f"{status.get('sweep_last_ended', 'absent')}, sweep_last_given_up {status.get('sweep_last_given_up', 'absent')}"]
    holds('pin_sweep_done', sweep_done, 'server', 'the sweep was forced and ended done, no DELETE given up (E5)')
    listings = [('after the sweep', after), ('at rest', rest)]
    holds('pin_seg_collected', collected(orphans, listings, e1, ask), 'server',
          f'S1: the {len(orphans)} segment(s) instance 1 PUT after its last commit DELETEd by the sweep (E1) and '
          'gone (E2)')
    per, _ = deleted_by_phase(e1, ask)
    counts = counts_differ(e1, ask, status) if accepted else ['no status of the sweep']
    if accepted and status.get('sweep_last_deleted_seg') == '0':
        counts.append('seg: E5 0, the segment phase deleted nothing')
    holds('pin_counts', counts, 'server', "S1: E5's deleted counts by phase are E1's, the segment phase's not 0: "
          + ', '.join(f"{p} {per[p]}/{status.get(f'sweep_last_deleted_{p}', '-')}" for p in PHASES))
    ref_maps = [('after the sweep', refs_sweep), ('at rest', refs_rest)]
    holds('pin_closure', closure_touched(prefix, ref_maps, rest, e1), 'server',
          f"S2: no DELETE of a live ref's commit (E1), each listed at rest (E2): "
          f"{', '.join(sorted(set(refs_sweep) | set(refs_rest)))}")
    holds('pin_not_put_again', put_again(e1, ask), 'server',
          'S2: no key the sweep DELETEd is PUT again after its DELETE (E1)')
    holds('pin_fsck', fsck_missing(fsck_text, fsck_rc, exact_text), 'server',
          'S2: fsck at rest clean, fsck --exact names nothing missing (E3, the same mark as the sweep\'s)')
    e4_pins(out, files, name, SKILLPUT_SNAP, holds,
            not any(ln.startswith('premise_published\tERROR') for ln in out.lines))

    hk = hook_key(serve_log)
    out.put('skillput_orphans', 'INFO', 'server',
            f"{len(orphans)} orphan segment(s): {', '.join(x[len(prefix):] for x in orphans[:4])}"
            f"{' ...' if len(orphans) > 4 else ''}; instance 1's last commit PUT began "
            f"{'never' if last_commit is None else f'{(serve2 - last_commit) / 1e9:.1f} s before instance 2'}; "
            f"the hook named {hk[len(prefix):] if hk and hk.startswith(prefix) else hk} "
            f"({'one of them' if hk in orphans else 'not one of them'})")
    extra = [ln for ln in exact_text.splitlines() if ln.startswith('extra\t')]
    out.put('skillput_exact', 'INFO', 'server', f'fsck --exact at rest: {len(extra)} extra (a commit the known '
            f"window kept is one): {', '.join(ln.split(chr(9), 1)[1][len(prefix):] for ln in extra[:4])}")
    out.put('skillput_sweep', 'INFO', 'server', ', '.join(f"{x} {status.get(f'sweep_last_{x}', '-')}" for x in (
        'reference_ms', 'roots', 'young', 'took_ms', 'live_slice_bytes', 'dead_slice_bytes', 'segment_bytes',
        'stray', 'given_up')))

    # The controls: each rule on the run's evidence with one thing falsified.
    head_key = f"{prefix}commit/{refs_rest.get('head') or refs_sweep.get('head') or '0' * 64}"
    got = {
        # The listing from before the sweep given as the one after and at rest.
        'ctl_seg_kept': collected(orphans, [('after the sweep', listed_before), ('at rest', listed_before)], e1, ask),
        # Head's commit gone from E2, and its DELETE in E1.
        'ctl_missing': closure_touched(prefix, ref_maps, {k_: v for k_, v in rest.items() if k_ != head_key},
                                       e1 + [{'seq': 0, 'begin': ask + 1, 'end': ask + 2, 'method': 'DELETE',
                                              'key': head_key, 'status': '204', 'outcome': 'ok'}]),
    }
    for c in SKILLPUT_CONTROLS:
        verdict, detail = control(c, name, 'caught' if got[c] else 'same')
        if verdict != 'ok':
            out.rc = max(out.rc, 1)
        out.put(c, verdict, 'check', f"{detail}: {'; '.join(got[c])[:200] if got[c] else 'nothing found'}")


def judge_senc(out, files):
    """S14: senc's lines into OUT, splain's with them."""
    judge_splain(out, files, 'senc')


JUDGES = {'srestart': judge_srestart, 'splain': judge_splain, 'skillput': judge_skillput, 'senc': judge_senc}


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if argv[:1] == ['last-write'] and len(argv) == 3:
        try:
            with open(argv[1], errors='replace') as f:
                print(last_write(read_put_log(f.read()), argv[2]))
        except (OSError, RigError) as e:
            print(f'sweep_check.py last-write: {e}', file=sys.stderr)
            return 2
        return 0
    if argv[:1] == ['quiet-after'] and len(argv) == 4:
        try:
            with open(argv[1], errors='replace') as f:
                objects = read_objects(f.read())
            with open(argv[2], errors='replace') as f:
                ref = read_status(f.read()).get('sweep_last_reference_ms', '')
        except (OSError, RigError) as e:
            print(f'sweep_check.py quiet-after: {e}', file=sys.stderr)
            return 2
        bad = quiet_after(objects, int(ref) if ref.isdigit() else ref, argv[3])
        for b in bad:
            print(b)
        return 1 if bad else 0
    if len(argv) not in (5, 6):
        print(__doc__, file=sys.stderr)
        return 2
    name, rdir = argv[0], argv[1]
    t0 = time.monotonic()
    lines, rc = judge(name, rdir)
    lines.append(f'time\tINFO\t[rig] {time.monotonic() - t0:.0f} s')
    with open(os.path.join(rdir, 'results.tsv'), 'a') as f:
        f.write(''.join(ln + '\n' for ln in lines))
    return rc


if __name__ == '__main__':
    sys.exit(main())
