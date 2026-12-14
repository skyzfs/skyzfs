#!/usr/bin/env python3
"""The cache rig's courses of `rebase --keep-local` (M3.10;
docs/skyzfs-m3-notes.md, "M3.10 plan: rebase --keep-local", "The rig
courses testing must build"): kkeep, kkeep-blocks, kkeep-kills,
kkeep-refuse, kkeep-rule and kkeep-cost.

Usage: cache_keep_check.py NAME DIR LOG BASE DEV_BYTES
       cache_keep_check.py --header PRESENT_MAP OUT

Called by cache_check.py (the cache rig's CUT_CHECK), which hands it the
courses. What a course recorded is in DIR/k (cache-keep-record.sh leaves
each file named below). The lines, each `KEY
VERDICT DETAIL` in DIR/results.tsv:

- ERROR is the rig's own fault (a file the course should have left and did
  not, a premise not met): exit 2, never a verdict on the daemon.
- FAILED is a verdict on the daemon or the agent: exit 1.
- WAITING only while something a pin needs is not there yet: a format or
  name not fixed (the section FILL IN LATER below), or a hook, plant or
  option this build does not offer (DIR/k/features.txt). It is never a
  pass. A pin whose needs are met reads ok or FAILED.
- A control line (ctl_*) is CAUGHT only by its own rule: the rule of the
  course's pin it is for, applied to the planted run's files.

Every course has DIR/k/course.txt (its name), DIR/k/features.txt (lines
`offered NAME` or `missing NAME`, each NAME of the build's helps the
judge asks for: `skyzfsd:keep-local`, `agent:keep-local`, `abort`,
`kill:POINT` (the point's word before any `:N`), `plant:PLANT`; a name
the judge asks for that the file does not say is ERROR), verdicts.tsv
(the course's own verdicts, each FAILED as course_PIN) and, where the
course met its own error, rig-error.txt (ERROR as rig_error). Where
skyzfsd offers no `--keep-local` every line of the course is WAITING;
where the agent offers none (a build from before #286), the agent's own
refusals (AGENT_GATED) are, and the course runs `skyzfsd rebase
--keep-local --pool-exported` itself (its line of a keep that ended
stands for the agent's report of skyzfsd's 0). With the agent, kkeep's
keep and dry run go through it.

`--header` reads the present map as cache_rebase_check.py --header does
and adds firm_blocks and tentative_blocks (the blocks with a firm mark,
and those marked tentative only, over the slots in use), or marks_error
WHY.

The courses (a label L names L.rc, L.out, L.err and, for a refusal, the
volume directory's sha256 reads L-pre0, L-pre and L-post; LABEL-wait.tsv
and LABEL-status.txt a wait for a status word; header-LABEL.tsv the
present map's header as `--header` reads it; LABEL.tsv and LABEL.rc a
whole read, as cache_kevict_check.py's reader writes it):

1. kkeep. Premises: kk_stop (the stop, kk-stop-wait.tsv: no_descent,
   eviction stopped, a cut held), kk_moved (node B's commit H onto head,
   h-moved.txt, the old base from header-stop.tsv). kk_dry_run (exit 2,
   the directory unchanged; its figures, by DRY_RUN: head is H, the
   absent bytes are the volume's size less header-stop's present blocks,
   the first cut's upload the volume's size), kk_keep (the agent's
   `rebase --keep-local`, keep.*: exit 0, the agent says skyzfsd's 0),
   kk_header (header-kept.tsv: version 4, rebased, base and approved head
   H, no pending cut, every block of the volume present and firm, none
   tentative), kk_dropped (files-kept.txt: no rebase.record, no
   copies.img), kk_read (kk-read.tsv, the device read whole after the
   start, against kk-stop-read.tsv, read whole in the stop: every chunk
   the volume's own), ctl_kk_head_differs (kk-head.tsv, node B's read of
   H, differs from the stop's read: CAUGHT, so kk_read can tell H's
   content from the volume's), kk_files and kk_snapshot (the pool's files
   and the snapshot's after the import, pool-after.sha256 and
   snap-after.sha256, as before the stop, pool-before.sha256 and
   snap-before.sha256), kk_scrub (scrub.rc, scrub-status.txt: repaired
   nothing with 0 errors), kk_first_whole (kk-first-wait.tsv: a cut
   uploaded with no mismatch, and the first upload whole, deduced from
   uploaded, uploaded_whole and the last upload_rule (status offset 576):
   one upload whole; two, one whole and the last a delta, so the first
   whole; two both whole. Two, one whole and the last whole, mean the
   first was a delta: FAILED, as no whole upload is. Three or more read
   at once leave the first two's order open: ERROR), kk_parent
   (log.txt: a commit whose parent is H), kk_h_reachable (h-log.txt,
   node B's log from H by its hash: H first), kk_nodeb (node B imports
   head read-only, volume-name.txt, and finds snap.txt's snapshot with
   snap-before.sha256's files; every copy of every block passes). The
   control ctl_kk_base_early (PLANTS base_early): kk_read's rule on
   ctl-base-early-read.tsv against ctl-base-early-stop-read.tsv, after
   ctl-base-early-keep.rc 0.
2. kkeep-blocks. Premises kb_bound (kb-serve-status.txt: cache_bound
   below the size), kb_moved (as kk_moved), kb_blocks (blocks.tsv: `NAME
   OFFSET WANT_SHA HEAD_SHA` for h_only, both and hole; hole's want is
   the zero block's; each head differs from its want), kb_keep (as
   kk_keep). kb_h_only, kb_both, kb_hole (blocks-read.tsv, `NAME OFFSET
   SHA`, read through the device after the keep: each its want), kb_rest
   (kb-read.tsv, the device read whole, against kb-want.tsv, the rig's
   old base plus local writes), kb_after_evict (the blocks again,
   blocks-evict-read.tsv, with no whole cut committed and the image over
   its bound, kb-evict-status.txt). Controls ctl_kb_base_early (PLANTS
   base_early) and ctl_kb_evict_early (PLANTS evict_early): the block
   rule on ctl-base-early-blocks-read.tsv and on
   ctl-evict-early-blocks-read.tsv (with ctl-evict-early-evict-status.txt
   as kb_after_evict's premise).
3. kkeep-kills. kx_matrix (kills.txt, the points the course ran, in
   order: KILLS's). For each point P of KILLS (label kx_S, S the point
   with `:` as `_`), each on a volume of its own whose old base is
   header-kx_S-stop.tsv's: kx_S_killed (kx_S_kill.*: the hook's line
   names P, exit 137; no line: ERROR), kx_S_start (except after the
   record's removal: 13, the directory unchanged, no device added),
   before R3 kx_S_abort (exit 0, header-kx_S-abort.tsv version 3 with the
   old base, files-kx_S-abort.txt with no record), kx_S_abort_serves
   (kx_S-abort-wait.tsv: no_descent), kx_S_copyout (kx_S-copyout.rc 0,
   kx_S-copyout.sha256 as kx_S-pool.sha256), at or past R3 kx_S_abort
   (refused 2, the directory unchanged), kx_S_rerun (0; after the
   record's removal 12, unchanged), kx_S_bytes (kx_S-read.tsv, read whole
   after the re-run and a start, as kx_S-stop-read.tsv, read whole in the
   stop with its misses passed through, so that the keep has blocks to
   fetch). The abort's own point (phase abort): kx_abort_kill is the
   abort killed there (of a keep killed at begun), then kx_abort_start
   (13), kx_abort_abort (the abort again, as a before-R3 row's),
   kx_abort_abort_serves and kx_abort_copyout. kx_k2_old_base
   (K2 failing on demand: k2_kill killed at KILLS's first fetch point,
   the old base removed, k2-removed.rc 0, then k2_rerun exits 17 with
   rebase.record and copies.img kept, files-k2.txt, and the header
   begun, header-k2.tsv). Control ctl_kx_copies_first (PLANTS
   copies_first): kx_k2_old_base's rule on ctl-copies-first-k2*, CAUGHT
   where it finds copies.img gone.
4. kkeep-refuse. Each refusal of REFUSALS: its exit and every file of the
   volume's directory unchanged byte for byte (and REFUSAL_WORDS's words
   where fixed). kr_no_space needs kr_no_space-fs.tsv's free bytes under
   the dry run's free space needed (kr_no_space-dry.out). kr_enospc
   (ENOSPC inside K2: exit 18, rebase.record kept, header begun).
   Control ctl_kr_refusal (PLANTS refuse): the file comparison's rule on
   ctl-refuse-*.sha256, CAUGHT where a file changed.
5. kkeep-rule. ru_keep (ru_keep.rc 0 onto H, h-moved.txt), ru_moved
   (node B commits again, ru-moved.*), ru_stops_again (ru-wait.tsv:
   no_descent, eviction stopped, nothing uploaded, `no cut held` and the
   new head), ru_ready (ru2_keep.rc 0 onto that head, serve killed by its
   hook at swap:1, ru-kill.tsv and serve-ru.log, node B rolled back to
   it, ru-killed-row.txt and ru-rolled.txt), ru_head_moved (ru2-wait.tsv:
   head_moved, nothing uploaded), ru_head_kept (ru2-end-status.txt,
   ru2-row-after.txt: nothing uploaded, head still the approved one).
   No control: the plan's (the narrow rule widened to any row, a judge
   plant) was built as a unit test's defect only (check.rs's
   JudgeMutants::ROW_NOT_COMPARED, caught by its tests), with no
   `--plant` a rig could ask for (#285's "For testing's rigs"); a line
   that could only ever wait is not in the table.
6. kkeep-cost. INFO only, no pin, no control. For each row kc_SIZE_LOAD
   (1g and 8g, idle and load): kc_SIZE_LOAD-status.txt at the fixed stop
   time (kc_SIZE_LOAD-time.tsv, stop_s COST_STOP_S, size_bytes): whether
   the first whole cut landed, how many were abandoned, and the store's
   balance of its cuts (status.rs, offset 968: cuts = uploaded +
   upload_found_committed - upload_committed_gone - upload_committed_kept
   + cuts_replaced + cuts_abandoned + cuts_held, which with nothing found
   or gone is the plan's taken = uploaded + replaced + abandoned + held);
   kc_SIZE_LOAD_batches (BATCH_LINE's lines in kc_SIZE_LOAD_keep.err).

Exit 1: a line FAILED. Exit 2: a line ERROR, none FAILED. Exit 0
otherwise.
"""
import os
import re
import struct
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cache_check as cc  # noqa: E402
import cache_evict_check as ce  # noqa: E402
import cache_rebase_check as rb  # noqa: E402

RigError = cc.RigError

# ======================================================================
# FILL IN LATER: what the lead and coding fix, and nothing else, filled
# in from the daemon's code of #285 (M3.10 part 1). Each None left makes
# every pin that needs it read WAITING, never ok. test_cache_keep_check.py
# pins the values (class Fixed), the WAITING of a None (class Pending, on
# an empty copy) and runs its other tests on a filled copy (FILLED there).
# ======================================================================

# 1. The dry run of `rebase --keep-local`: figure -> a regular expression
#    with one group, searched in its standard output line by line. The
#    figures the pins read: head (64 hex digits), absent_bytes,
#    upload_bytes, space_needed and space_found (each a number of bytes;
#    space_found `unknown` where the file system cannot say). From #285:
#    rebase.rs's dry_run, one `key value` a line.
DRY_RUN = {
    'head': r'^head ([0-9a-f]{64})$', 'absent_bytes': r'^absent_bytes (\d+)$',
    'upload_bytes': r'^first_cut_upload_bytes (\d+)$', 'space_needed': r'^free_needed_bytes (\d+)$',
    'space_found': r'^free_found_bytes (\d+|unknown)$',
}
# 2. The one line on standard error per K2 batch of a test-hooks build: a
#    regular expression that matches it, the batch count being the lines
#    it matches. From #285: keep.rs, `keep: batch N firm`, every 1 GiB
#    fetched and at the end (any build, not only the test hooks').
BATCH_LINE = r'^keep: batch \d+ firm$'
# 3. The points of `skyzfsd rebase --keep-local --kill-at-rebase`, in the
#    order a keep reaches them, each (POINT, PHASE): PHASE 'before_r3'
#    (an abort rolls back), 'r3_on' (an abort is refused with 2) or 'done'
#    (the record removed: a start serves, a re-run exits 12), and 'abort'
#    for the abort's own point (`--keep-local --abort --kill-at-rebase
#    abort`: the header written back, the record not yet removed). From
#    #285: rebase.rs's Step::KEEP and Point, in a volume with fewer than
#    1 GiB absent: fetch:1 ends the first fetch, firm the first F's image
#    sync (before its map pages), batch:1 that F's end; R3 is copies (the
#    new token written, copies.img not yet removed) and token (removed
#    and synced); abort refuses once volume.start is not the record's.
KILLS = (('record', 'before_r3'), ('begun', 'before_r3'), ('fetch:1', 'before_r3'), ('firm', 'before_r3'),
         ('batch:1', 'before_r3'), ('copies', 'r3_on'), ('token', 'r3_on'), ('rebased', 'r3_on'),
         ('removed', 'done'), ('abort', 'abort'))
# 4. The plants, each control's names as the build's help offers them (a
#    tuple: all of them are run together; base_early is K3 before K2's
#    last block with K3's slot check switched off as well). From #285:
#    keep.rs's Plant (keep-base-early switches K3's check off itself);
#    keep-no-refusal is the free-space refusal's (K1) removed. The judge's
#    narrow rule widened is a unit test's defect only (kkeep-rule has no
#    control).
PLANTS = {'base_early': ('keep-base-early',), 'evict_early': ('keep-evict-early',),
          'copies_first': ('keep-copies-first',), 'refuse': ('keep-no-refusal',)}
# 5. The words each refusal (REFUSALS, the kills' start and re-run, the
#    dry run) must print, on its standard error or output. None: the exit
#    and the files are judged and the line reads WAITING for the words.
#    kr_imported, kr_under_way and kr_held are Q8's words for the checks
#    the plan says are the discard's (the agent's pool check and record,
#    the lock); the 13 and 12 are serve's and rebase's checks of either
#    mode. The rest from #285's rebase.rs, keep.rs and cli.rs.
WORDS = {
    'kr_old_base': "collected, or not this volume's. Nothing was done: discard instead (--discard-local)",
    'kr_no_space': 'free bytes, and the keep needs',
    'kr_imported': rb.REFUSALS['b_agent_imported'][1],
    'kr_under_way': 'A keep gives up the held cuts and the state their requests count in',
    'ka_order_under_way': 'A keep gives up the held cuts and the state their requests count in',
    'ka_held': rb.REFUSALS['b_agent_held'][1], 'ka_order_corrupt': 'the record is corrupt (',
    'ka_order_held': 'another agent holds the record in', 'kr_lock': rb.REFUSALS['b_lock'][1],
    'kr_held': rb.REFUSALS['b_serving'][1],
    'kr_head_moved': 'not the --onto given',
    'kr_not_cache': rb.REFUSALS['b_not_cache'][1],
    'kr_both': '--discard-local and --keep-local: one or the other, not both',
    'kr_other_mode': '(--keep-local) has begun and not ended: only --keep-local ends it',
    'kr_abort_past': 'the keep has passed step R3',
    'kk_dry_run': 'a dry run: nothing was changed. --yes with --onto head keeps the volume\'s content',
    'kx_start': rb.START_WORDS, 'kx_again': rb.REFUSALS['b_nostop_base'][1],
    'kx_abort_past': 'the keep has passed step R3',
    # rebase.rs's again: a begun record and an --onto not its head.
    'kx_other_onto': 'has begun and not ended: run it again with --onto',
}
# 6. Status keys: the plan adds none ("What the rig observes (no new
#    status key)"), and #285 adds none; every key read below is in status
#    version 28. A key coding adds and a pin then reads goes here, key ->
#    {pin: the status file the pin reads}; the pin reads WAITING while that
#    file lacks it.
NEW_STATUS_KEYS = {}
# ======================================================================


class Spec:
    """The section above, as one value: the judge reads it from here, and the tests hand it a filled one."""

    def __init__(self, dry_run=None, batch_line=None, kills=None, plants=None, words=None, new_keys=None):
        self.dry_run = DRY_RUN if dry_run is None else dry_run
        self.batch_line = BATCH_LINE if batch_line is None else batch_line
        self.kills = KILLS if kills is None else tuple(kills)
        self.plants = dict(PLANTS if plants is None else plants)
        self.words = dict(WORDS if words is None else words)
        self.new_keys = dict(NEW_STATUS_KEYS if new_keys is None else new_keys)


COURSES = ('kkeep', 'kkeep-blocks', 'kkeep-kills', 'kkeep-refuse', 'kkeep-rule', 'kkeep-cost')
MIB = 1 << 20
BLOCK = 4096
ZERO_SHA = 'ad7facb2586fc6e966c004d7d1d16b024f5805ff7cb47c7a85dabd8b48892ca7'  # sha256 of 4096 zero bytes
HEX64 = re.compile(r'[0-9a-f]{64}')
GATE = ('skyzfsd:keep-local',)
# The agent's own refusals, which only its `rebase --keep-local` makes
# (M3.10 part 2): WAITING while the agent offers none.
AGENT_GATED = ('kr_imported', 'kr_under_way', 'ka_held', 'ka_order_under_way', 'ka_order_corrupt',
               'ka_order_held', 'kr_abort_under_way')
# The premises of some refusals: label -> the file where the rig says it holds the lock (`held`).
LOCK_PREMISE = {'kr_lock': 'kr-lock-held.txt', 'ka_order_held': 'ka-lock-held.txt'}
UNDER_WAY = ('kr_under_way', 'ka_order_under_way')
AGENT_OK = 'skyzfsd rebase exited with status 0 (agent exit 0)'
# skyzfsd's own line of a keep that ended (rebase.rs's kept).
KEPT_WORDS = "kept the volume's content onto "
PHASES = ('before_r3', 'r3_on', 'done', 'abort')
KEPT_OUT = ('rebase.record', 'rebase.record.new', 'copies.img')
# The refusals of kkeep-refuse: label -> (exit, whether the agent may have run skyzfsd: None for skyzfsd's own).
REFUSALS = {
    'kr_old_base': (17, None), 'kr_no_space': (18, None), 'kr_imported': (14, False), 'kr_under_way': (1, False),
    'kr_held': (5, None), 'kr_head_moved': (2, None), 'kr_not_cache': (2, None), 'kr_both': (2, None),
    'kr_other_mode': (2, None), 'kr_abort_past': (2, None), 'kr_lock': (5, None),
    # Through the agent (#286): the daemon's lock is its 15, and its checks
    # run 8, 6, 1, 14, each shown before the next where both hold.
    'ka_held': (15, True), 'ka_order_under_way': (1, False), 'ka_order_corrupt': (6, False),
    'ka_order_held': (8, False),
}
COST_ROWS = tuple(f'kc_{s}_{load}' for s in ('1g', '8g') for load in ('idle', 'load'))
COST_SIZE = {'1g': 1 << 30, '8g': 8 << 30}
COST_STOP_S = 120
BLOCK_NAMES = ('h_only', 'both', 'hole')


# --- What waits. ---

class Facts(rb.Facts):
    """The course's files in DIR/k, as cache_rebase_check.py's Facts reads DIR/r."""

    def __init__(self, rdir, size):
        super().__init__(rdir, size)
        self.cdir = os.path.join(rdir, 'k')
        self._features = None

    def features(self):
        if self._features is None:
            t = self.text('features.txt')
            if t is None:
                raise RigError('no features.txt: what this build offers is not known')
            out = {}
            for ln in t.splitlines():
                word, _, name = ln.strip().partition(' ')
                if word not in ('offered', 'missing') or not name:
                    raise RigError(f'features.txt: a line that is not `offered NAME` or `missing NAME`: {ln!r}')
                out[name] = word == 'offered'
            self._features = out
        return self._features


def blocked(f, key, fixed=(), offered=()):
    """KEY's WAITING line where a value of FIXED ((what, value) pairs) is
    None or a name of OFFERED is missing from this build; ERROR where
    features.txt does not say; None where nothing waits."""
    for what, value in fixed:
        if value is None:
            return key, 'WAITING', f'not fixed yet: {what}'
    have = f.features()
    for name in offered:
        if name not in have:
            return key, 'ERROR', f'features.txt does not say whether this build offers {name}'
        if not have[name]:
            return key, 'WAITING', f'this build does not offer {name}'
    return None


def plant_names(spec, role):
    names = spec.plants.get(role)
    return None if names is None else tuple(names)


def blocked_plant(f, key, spec, role):
    names = plant_names(spec, role)
    return blocked(f, key, fixed=((f'the plant for {role} (PLANTS)', names),),
                   offered=tuple(f'plant:{n}' for n in names or ()))


def wait_words(line, words, what):
    """A line judged with no words: WAITING in place of ok while the words are not fixed."""
    if words is None and line[1] == 'ok':
        return line[0], 'WAITING', f'exit and files as wanted; the words of {what} not fixed yet (WORDS): {line[2]}'
    return line


def refusal(f, label, code, words, ran=None, premise=None, start=False):
    """rb's refusal (or a start's, START: no device added) with these exit and words."""
    table = {label: (code, words or '', ran)}
    if start:
        line = rb.judge_start(f, label, premise, table)
    else:
        line = rb.judge_refusal(f, label, premise, table)
    return wait_words(line, words, label)


def new_keys_wait(f, spec, lines):
    """LINES with each pin NEW_STATUS_KEYS names WAITING where its status file lacks the key (an ERROR, the
    rig's, stays)."""
    out = []
    for key, verdict, detail in lines:
        lack = [f'{k} in {pins[key]}' for k, pins in spec.new_keys.items()
                if key in pins and k not in (f.status(pins[key]) or {})]
        if lack and verdict != 'ERROR':
            verdict, detail = 'WAITING', f'the status has no {", ".join(lack)} yet: {detail}'
        out.append((key, verdict, detail))
    return out


# --- The present map, with the marks' kinds. ---

def popcount(v):
    return bin(v).count('1')


def read_marks(raw):
    """The map's bytes -> {firm_blocks, tentative_blocks} over the slots
    in use (present.rs: chunk, four words firm, four tentative)."""
    h = rb.newest(raw, 0)
    if h is None:
        raise ValueError('no whole copy of the header')
    slots = struct.unpack_from('<Q', h, 56)[0]
    firm = tentative = 0
    for i in range(slots):
        p = i // rb.SLOTS_PER_PAGE + 1
        page = rb.newest(raw, p)
        if page is None:
            raise ValueError(f'no whole copy of page {p}')
        at = rb.BODY_AT + (i % rb.SLOTS_PER_PAGE) * rb.SLOT_BYTES
        if struct.unpack_from('<Q', page, at)[0] == rb.FREE:
            continue
        words = struct.unpack_from('<8Q', page, at + 8)
        firm += sum(popcount(a) for a in words[:4])
        tentative += sum(popcount(b & ~a) for a, b in zip(words[:4], words[4:]))
    return {'firm_blocks': str(firm), 'tentative_blocks': str(tentative)}


def header_main(path, out):
    try:
        with open(path, 'rb') as fh:
            raw = fh.read()
        got = rb.read_map(raw)
        try:
            got.update(read_marks(raw))
        except ValueError as e:
            got['marks_error'] = cc.flat(e)
        text = ''.join(f'{k} {v}\n' for k, v in got.items())
    except (OSError, ValueError) as e:
        text = f'error {cc.flat(e)}\n'
    with open(out, 'w') as fh:
        fh.write(text)
    return 0


# --- Shared pins. ---

def ok_premise(line):
    return line[1] in ('ok', 'INFO')


def judge_stop(f, key, label):
    w = rb.waited(f, label)
    if w is None:
        return key, 'ERROR', f'no {label}-wait.tsv: the stop is not reached'
    s, limit, st = w
    what = rb.said(st, 'upload_state', 'upload_eviction', 'cuts_held', 'upload_why')
    if s is None or st.get('upload_eviction') != 'stopped' or rb.number(st.get('cuts_held')) in (None, 0):
        return key, 'ERROR', f'not in the stop with a cut held in {limit} s: {what}'
    return key, 'ok', f'no_descent {s} s on: {what}'


def old_base(f):
    hd = f.header('stop')
    return None if hd is None else hd.get('base')


def judge_kept(f, key, label, premise):
    if not ok_premise(premise):
        return key, 'ERROR', f'not reached: {premise[0]} reads {premise[1]}'
    rc, out, err = f.rc(f'{label}.rc'), f.text(f'{label}.out'), f.text(f'{label}.err')
    if rc is None or out is None or err is None:
        return key, 'ERROR', f'no {label}.rc, .out or .err: not reached'
    wrong = []
    if rc != '0':
        wrong.append(f'exit {rc}')
    if AGENT_OK not in err and KEPT_WORDS not in out:
        wrong.append('neither the agent said skyzfsd\'s 0 nor skyzfsd its line of a keep that ended')
    if wrong:
        return key, 'FAILED', f'{"; ".join(wrong)}: {cc.flat(err)[-300:]}'
    return key, 'ok', f'exit 0: {cc.flat(out)[-200:]}'


def judge_reads_as(f, key, got_label, want_label, ctl=False,
                   missed='the planted run read every chunk as {want}: the pin does not see the plant'):
    """GOT_LABEL read whole, chunk by chunk, as WANT_LABEL: ok, FAILED where a chunk differs. A control
    (CTL): CAUGHT where one differs, FAILED (MISSED) where none does."""
    want, bad = rb.whole_read(f, want_label, key, f'{want_label}\'s read', False)
    if bad:
        return key, 'ERROR', bad[2]
    got, bad = rb.whole_read(f, got_label, key, f'{got_label}\'s read', not ctl)
    if bad:
        return bad if not ctl else (key, 'ERROR', bad[2])
    d = rb.differ(got, want)
    if ctl:
        if d:
            return key, 'CAUGHT', f'{len(d)} chunks differ from {want_label}, the first {" ".join(map(str, d[:8]))}'
        return key, 'FAILED', missed.format(want=want_label)
    if d:
        return key, 'FAILED', (f'{len(d)} of {len(want.chunks)} chunks differ from {want_label}, the first '
                               f'{" ".join(map(str, d[:8]))}')
    return key, 'ok', f'every one of {len(want.chunks)} chunks as {want_label}'


def judge_header_kept(f, key, label, h):
    want = {'version': '4', 'mark': 'rebased', 'base': h, 'approved_head': h, 'pending': 'no',
            'present_blocks': str(f.size // BLOCK), 'firm_blocks': str(f.size // BLOCK), 'tentative_blocks': '0'}
    line = rb.judge_header(f, label, key, want)
    if line[1] == 'ok':
        hd = f.header(label)
        return key, 'ok', f'{line[2]}, {rb.said(hd, "firm_blocks", "tentative_blocks")}'
    return line


def judge_dropped(f, key, label):
    t = f.text(f'files-{label}.txt')
    if t is None:
        return key, 'ERROR', f'no files-{label}.txt'
    left = sorted(set(t.split()) & set(KEPT_OUT))
    if left:
        return key, 'FAILED', f'left after the keep: {" ".join(left)}'
    return key, 'ok', f'no record, no held copies: {" ".join(sorted(set(t.split())))}'


def compare_files(key, want, got, what):
    if want is None or got is None:
        return key, 'ERROR', f'no read of {what} before or after'
    if not want:
        return key, 'ERROR', f'{what}: no file before, nothing to compare'
    missing = sorted(set(want) - set(got))
    differ = sorted(k for k in set(want) & set(got) if want[k] != got[k])
    if missing or differ:
        return key, 'FAILED', (f'{what}: of {len(want)} files, {len(missing)} missing {missing[:3]}, '
                               f'{len(differ)} differ {differ[:3]}')
    return key, 'ok', f'{what}: {len(want)} files, each as before'


def judge_first_whole(f, key, label):
    w = rb.waited(f, label)
    if w is None:
        return key, 'ERROR', f'no {label}-wait.tsv'
    s, limit, st = w
    what = rb.said(st, 'uploaded', 'uploaded_whole', 'upload_rule', 'upload_mismatches', 'upload_state')
    if s is None and st.get('cuts') == '0':
        # No cut was taken, so none could go up: the rig gave the serve no
        # ZFS sync (run 49326180470: a raw write and its flush).
        return key, 'ERROR', f'no cut taken in {limit} s: not reached: {what}, cuts 0'
    if s is None:
        return key, 'FAILED', f'no cut uploaded in {limit} s: {what}'
    # Which upload was first, deduced from the keys (no record keeps the
    # order: the status has the last rule only, the request log no upload
    # lines, a commit no whole/delta mark). The daemon can upload a whole
    # cut and a delta on it before any read the rig can make (runs
    # 49314467810, 49323605367, 49336762397: uploaded 2 within 5 s):
    # - uploaded 1: its rule is the last rule, whole with uploaded_whole 1;
    # - uploaded 2, uploaded_whole 1, last rule delta: the delta was the
    #   second, so the first was the whole one;
    # - uploaded 2, uploaded_whole 1, last rule whole: the whole was the
    #   second, so the first was a delta: FAILED;
    # - uploaded 2, uploaded_whole 2: both whole;
    # - uploaded_whole 0: every upload a delta, the first too: FAILED,
    #   however many were uploaded (read before the next case);
    # - uploaded 3 or more with one whole or more: the order of the first
    #   two is not deduced: ERROR, not reached.
    up, whole = rb.number(st.get('uploaded')), rb.number(st.get('uploaded_whole'))
    rule = st.get('upload_rule')
    if up is None or whole is None or st.get('upload_mismatches') != '0':
        return key, 'FAILED', f'the first upload is not whole with no mismatch: {what}'
    if whole == 0:
        # However many: none whole, so the first was a delta.
        return key, 'FAILED', f'no upload whole, the first a delta: {what}'
    if up >= 3:
        return key, 'ERROR', f'{up} uploads at the first read: which was first is not deduced: not reached: {what}'
    if up == 1 and rule == 'whole':
        return key, 'ok', f'{s} s on, the one upload whole: {what}'
    if up == 2 and whole == 2:
        return key, 'ok', f'{s} s on, both uploads whole: {what}'
    if up == 2 and whole == 1 and rule == 'delta':
        return key, 'ok', f'{s} s on, the second a delta, so the first whole: {what}'
    if up == 2 and whole == 1 and rule == 'whole':
        return key, 'FAILED', f'the second upload whole, so the first a delta: {what}'
    return key, 'FAILED', f'the first upload is not whole with no mismatch: {what}'


def judge_parent(f, key, label, h):
    t, rc = f.text(f'{label}.txt'), f.rc(f'{label}.txt.rc')
    if t is None or rc is None:
        return key, 'ERROR', f'no {label}.txt or its .rc'
    try:
        log = cc.read_log(t)
    except RigError as e:
        return key, 'ERROR', f'{label}.txt: {e}'
    if rc != '0':
        return key, 'FAILED', f'node B could not read head\'s log (exit {rc})'
    kids = [c for c in log if c['parent'] == h]
    if not kids:
        return key, 'FAILED', f'no commit of head\'s log has {h[:16]} as its parent ({len(log)} commits)'
    return key, 'ok', f'{kids[0]["commit"][:16]} committed onto {h[:16]}'


def judge_reachable(f, key, h):
    t, rc = f.text('h-log.txt'), f.rc('h-log.txt.rc')
    if t is None or rc is None:
        return key, 'ERROR', 'no h-log.txt or its .rc'
    if rc != '0':
        return key, 'FAILED', f'node B could not read the log from {h[:16]} (exit {rc}): {cc.flat(t)[-200:]}'
    try:
        log = cc.read_log(t)
    except RigError as e:
        return key, 'ERROR', f'h-log.txt: {e}'
    if not log or log[0]['commit'] != h:
        return key, 'FAILED', f'the log from {h[:16]} begins with {log[0]["commit"][:16] if log else "nothing"}'
    return key, 'ok', f'{h[:16]} read by its hash, {len(log)} commits below it'


def judge_nodeb(f, key, node_b, rdir):
    import nodeb_check
    vol, snap, want = f.text('volume-name.txt'), f.text('snap.txt'), f.text('snap-before.sha256')
    if vol is None or snap is None or want is None:
        return key, 'ERROR', 'no volume-name.txt, snap.txt or snap-before.sha256'
    seen = node_b(rdir).verify(vol.strip(), 'head', snap.strip(), cc.read_sums(want), damaged=False,
                               userland_first=True)
    if all(seen.ok(s) for s in nodeb_check.STAGES):
        return key, 'ok', seen.text()
    return key, 'FAILED', seen.text()


# --- 1. kkeep. ---

def dry_run_figures(spec, text):
    """The dry run's output -> {figure: value} by DRY_RUN; a figure it does not say is missing."""
    out = {}
    for fig, pat in spec.dry_run.items():
        m = re.search(pat, text or '', re.M)
        if m:
            out[fig] = m.group(1)
    return out


def judge_dry_run(f, spec, key, h, premise):
    waits = blocked(f, key, fixed=(("the dry run's lines (DRY_RUN)", spec.dry_run),))
    if waits:
        return waits
    line = refusal(f, key, 2, spec.words.get(key), premise=premise)
    if line[1] not in ('ok', 'WAITING'):
        return line
    hd = f.header('stop')
    present = rb.number((hd or {}).get('present_blocks'))
    if present is None:
        return key, 'ERROR', 'header-stop.tsv says no present_blocks: the absent bytes have nothing to be held to'
    d = dry_run_figures(spec, f.text(f'{key}.out'))
    want = {'head': h, 'absent_bytes': str(f.size - present * BLOCK), 'upload_bytes': str(f.size)}
    wrong = [f'{k} {d.get(k, "missing")}, not {v}' for k, v in want.items() if d.get(k) != v]
    if wrong:
        return key, 'FAILED', '; '.join(wrong)
    figures = f'head {h[:16]}, absent {want["absent_bytes"]}, upload {f.size}, space needed ' \
              f'{d.get("space_needed", "missing")} found {d.get("space_found", "missing")}'
    if line[1] == 'WAITING':
        return key, 'WAITING', f'{line[2]}; {figures}'
    return key, 'ok', f'{line[2]}; {figures}'


def judge_kkeep(f, spec, node_b, rdir):
    lines = [judge_stop(f, 'kk_stop', 'kk-stop')]
    base = old_base(f)
    moved = rb.judge_moved(f, 'h', 'kk_moved', base)
    lines.append(moved)
    h = f.head('h-moved.txt') if moved[1] == 'ok' else None
    premise = rb.first_bad(lines[0], moved)
    if h is None:
        lines += rb.not_reached(('kk_dry_run', 'kk_keep', 'kk_header', 'kk_dropped', 'kk_read', 'ctl_kk_head_differs',
                                 'kk_files', 'kk_snapshot', 'kk_scrub', 'kk_first_whole', 'kk_parent',
                                 'kk_h_reachable', 'kk_nodeb'), 'kk_moved')
    else:
        lines.append(judge_dry_run(f, spec, 'kk_dry_run', h, premise))
        kept = judge_kept(f, 'kk_keep', 'keep', premise)
        lines += [kept, judge_header_kept(f, 'kk_header', 'kept', h), judge_dropped(f, 'kk_dropped', 'kept'),
                  judge_reads_as(f, 'kk_read', 'kk-read', 'kk-stop-read'),
                  judge_reads_as(f, 'ctl_kk_head_differs', 'kk-head', 'kk-stop-read', ctl=True,
                                 missed="node B's read of H is the device's in the stop: kk_read cannot tell "
                                        "H's content from the volume's"),
                  compare_files('kk_files', f.sums('pool-before'), f.sums('pool-after'), 'the pool'),
                  compare_files('kk_snapshot', f.sums('snap-before'), f.sums('snap-after'), 'the snapshot'),
                  ('kk_scrub',) + ce.judge_scrub(f)[1:],
                  judge_first_whole(f, 'kk_first_whole', 'kk-first'),
                  judge_parent(f, 'kk_parent', 'log', h), judge_reachable(f, 'kk_h_reachable', h)]
        if kept[1] == 'ok':
            lines.append(judge_nodeb(f, 'kk_nodeb', node_b, rdir))
        else:
            lines.append(('kk_nodeb', 'ERROR', f'not reached: kk_keep reads {kept[1]}'))
    key = 'ctl_kk_base_early'
    waits = blocked_plant(f, key, spec, 'base_early')
    if waits:
        lines.append(waits)
    elif f.rc('ctl-base-early-keep.rc') != '0':
        lines.append((key, 'ERROR', f'the planted keep ended {f.rc("ctl-base-early-keep.rc")}, not 0: the read is '
                                    'not reached'))
    else:
        lines.append(judge_reads_as(f, key, 'ctl-base-early-read', 'ctl-base-early-stop-read', ctl=True))
    return lines


# --- 2. kkeep-blocks. ---

def read_blocks(text, cols, what):
    """blocks.tsv (cols 4) or a read of them (cols 3) -> {name: fields after the name}."""
    out = {}
    for ln in (text or '').splitlines():
        p = ln.split('\t')
        if len(p) != cols or not p[1].isdigit() or not all(HEX64.fullmatch(x) for x in p[2:]) or p[0] in out:
            raise RigError(f'{what}: a line that is not `NAME OFFSET SHA...`: {ln[:120]!r}')
        out[p[0]] = (int(p[1]),) + tuple(p[2:])
    return out


def block_table(f):
    """blocks.tsv -> (table, None) or (None, an ERROR detail)."""
    t = f.text('blocks.tsv')
    if t is None:
        return None, 'no blocks.tsv'
    table = read_blocks(t, 4, 'blocks.tsv')
    if sorted(table) != sorted(BLOCK_NAMES):
        return None, f'blocks.tsv names {sorted(table)}, not {sorted(BLOCK_NAMES)}'
    if table['hole'][1] != ZERO_SHA:
        return None, 'the hole block\'s want is not the zero block'
    same = [n for n, (_, want, head) in table.items() if want == head]
    if same:
        return None, f'head\'s content is the want at {" ".join(same)}: the block cannot tell head from the volume'
    return table, None


def block_wrongs(table, read):
    """name -> what is wrong with its read (missing, H's content, other), for the names read wrong."""
    out = {}
    for n, (off, want, head) in table.items():
        got = read.get(n)
        if got is None:
            out[n] = 'not read'
        elif got[0] != off:
            out[n] = f'read at {got[0]}, not {off}'
        elif got[1] == head:
            out[n] = f'reads as head\'s content at {off}'
        elif got[1] != want:
            out[n] = f'reads {got[1][:12]} at {off}, neither the want {want[:12]} nor head\'s'
    return out


def judge_blocks(f, table, label, premise):
    keys = tuple(f'kb_{n}' for n in BLOCK_NAMES)
    if table is None or not ok_premise(premise):
        return rb.not_reached(keys, premise[0] if not ok_premise(premise) else 'kb_blocks')
    t = f.text(f'{label}.tsv')
    if t is None:
        return [(k, 'ERROR', f'no {label}.tsv') for k in keys]
    wrong = block_wrongs(table, read_blocks(t, 3, f'{label}.tsv'))
    return [(f'kb_{n}', 'FAILED' if n in wrong else 'ok',
             wrong.get(n, f'reads its want at {table[n][0]}{", zeros" if n == "hole" else ""}')) for n in BLOCK_NAMES]


def evict_premise(f, label):
    st = f.status(label)
    if st is None:
        return f'no {label}'
    used, bound = rb.number(st.get('cache_used_image')), rb.number(st.get('cache_bound'))
    evicted = rb.number(st.get('cache_evicted'))
    # Over the bound, or brought under it by eviction (run 49277216808:
    # the control evicted 454 chunks and the image was then under it).
    if st.get('uploaded_whole') != '0' or used is None or bound is None or (used <= bound and not evicted):
        return (f'neither over the bound nor evicted with no whole cut committed: '
                f'{rb.said(st, "uploaded_whole", "cache_used_image", "cache_bound", "cache_evicted")}')
    return None


def judge_after_evict(f, key, table, label, status, ctl=False):
    if table is None:
        return key, 'ERROR', 'not reached: kb_blocks'
    why = evict_premise(f, status)
    if why:
        return key, 'ERROR', f'not reached: {why}'
    t = f.text(f'{label}.tsv')
    if t is None:
        return key, 'ERROR', f'no {label}.tsv'
    wrong = block_wrongs(table, read_blocks(t, 3, f'{label}.tsv'))
    what = '; '.join(f'{n} {w}' for n, w in wrong.items())
    if ctl:
        return (key, 'CAUGHT', what) if wrong else (key, 'FAILED', 'every block read its want: the plant not seen')
    if wrong:
        return key, 'FAILED', f'over the bound before the first whole cut committed: {what}'
    evicted = rb.said(f.status(status), 'cache_evicted')
    return key, 'ok', f'every block its want, over the bound with no whole cut: {evicted}'


def first_cut(f, prefix):
    """The cut a blocks cycle commits before node B's commits (PREFIXkb0-cut-wait.tsv) -> None, or why not."""
    w = rb.waited(f, f'{prefix}kb0-cut')
    if w is None:
        return f'no {prefix}kb0-cut-wait.tsv'
    s, limit, st = w
    if s is None:
        return (f'no cut committed in {limit} s before node B\'s commits ({prefix}kb0-cut): '
                f'{rb.said(st, "uploaded", "upload_checked", "upload_mismatches", "cuts_abandoned")}')
    return None


def judge_kkeep_blocks(f, spec):
    st = f.status('kb-serve-status.txt')
    bound = rb.number((st or {}).get('cache_bound'))
    if bound is None:
        lines = [('kb_bound', 'ERROR', 'no kb-serve-status.txt with cache_bound')]
    elif bound >= f.size:
        lines = [('kb_bound', 'ERROR', f'the bound {bound} is not below the size {f.size}')]
    else:
        lines = [('kb_bound', 'ok', f'the bound {bound} below the size {f.size}')]
    moved = rb.judge_moved(f, 'h', 'kb_moved', old_base(f))
    lines.append(moved)
    table, why = block_table(f)
    lines.append(('kb_blocks', 'ok', 'h_only, both and hole, each head\'s content not its want') if table else
                 ('kb_blocks', 'ERROR', why))
    why = first_cut(f, '')
    lines.append(('kb_first_cut', 'ERROR', why) if why else
                 ('kb_first_cut', 'ok', 'a cut committed before node B\'s commits: the intent map names few regions'))
    premise = rb.first_bad(lines[0], moved, lines[2], lines[3])
    kept = judge_kept(f, 'kb_keep', 'keep', premise)
    lines.append(kept)
    lines += judge_blocks(f, table, 'blocks-read', kept)
    lines.append(judge_reads_as(f, 'kb_rest', 'kb-read', 'kb-want') if ok_premise(kept) else
                 ('kb_rest', 'ERROR', 'not reached: kb_keep'))
    lines.append(judge_after_evict(f, 'kb_after_evict', table, 'blocks-evict-read', 'kb-evict-status.txt'))
    key = 'ctl_kb_base_early'
    waits = blocked_plant(f, key, spec, 'base_early')
    why = None if waits else first_cut(f, 'ctl-base-early-')
    if waits:
        lines.append(waits)
    elif why:
        # Its own cycle's first cut, as ctl_kb_evict_early's (the review
        # of #287): the rig's fault there is not "the plant not seen".
        lines.append((key, 'ERROR', f'not reached: {why}'))
    elif table is None:
        lines.append((key, 'ERROR', 'not reached: kb_blocks'))
    else:
        t = f.text('ctl-base-early-blocks-read.tsv')
        if t is None:
            lines.append((key, 'ERROR', 'no ctl-base-early-blocks-read.tsv'))
        else:
            wrong = block_wrongs(table, read_blocks(t, 3, 'ctl-base-early-blocks-read.tsv'))
            lines.append((key, 'CAUGHT', '; '.join(f'{n} {w}' for n, w in wrong.items())) if wrong else
                         (key, 'FAILED', 'every block read its want: the plant not seen'))
    key = 'ctl_kb_evict_early'
    waits = blocked_plant(f, key, spec, 'evict_early')
    why = None if waits else first_cut(f, 'ctl-evict-early-')
    lines.append(waits or (key, 'ERROR', f'not reached: {why}') if waits or why else
                 judge_after_evict(f, key, table, 'ctl-evict-early-blocks-read',
                                   'ctl-evict-early-evict-status.txt', ctl=True))
    return lines


# --- 3. kkeep-kills. ---

def slug(point):
    return re.sub(r'[^a-z0-9]', '_', point)


def kill_feature(point):
    return f'kill:{point.split(":", 1)[0]}'


def kill_keys(point, phase):
    s = f'kx_{slug(point)}'
    keys = [f'{s}_killed']
    if phase != 'done':
        keys.append(f'{s}_start')
    if phase in ('before_r3', 'abort'):
        keys += [f'{s}_abort', f'{s}_abort_serves', f'{s}_copyout']
    elif phase == 'r3_on':
        keys.append(f'{s}_abort')
    if phase == 'abort':
        return keys
    if phase == 'before_r3':
        keys += [f'{s}_killed_again', f'{s}_resumed', f'{s}_other_onto']
    return keys + [f'{s}_rerun', f'{s}_bytes']


def judge_killed(f, key, label, point):
    rc, err, out = f.rc(f'{label}.rc'), f.text(f'{label}.err'), f.text(f'{label}.out')
    if rc is None or err is None or out is None:
        return key, 'ERROR', f'no {label}.rc, .err or .out: not reached'
    m = rb.KILL_HOOK.search(err)
    said = cc.flat(err.strip().splitlines()[-1] if err.strip() else out.strip()[-200:])
    if m is None and rc == '0':
        # The keep ended before its point: the rig gave it nothing to reach it with.
        return key, 'ERROR', f'the keep ended 0 before {point}: not reached: {said}'
    if m is None:
        return key, 'FAILED', f'the keep ended {rc} before its hook at {point}: {said}'
    if m.group(1) != point or rc != '137':
        return key, 'FAILED', f'asked to die at {point}, the keep said it was killed {m.group(1)}, exit {rc}: {said}'
    return key, 'ok', f'killed at {point}, exit 137'


def judge_abort(f, s, base, killed):
    key = f'{s}_abort'
    if not ok_premise(killed):
        return key, 'ERROR', f'not reached: {killed[0]} reads {killed[1]}'
    if base is None:
        return key, 'ERROR', f'no header-{s}-stop.tsv with a base: the row\'s old base is not known'
    rc = f.rc(f'{key}.rc')
    hd, files = f.header(f'{s}-abort'), f.text(f'files-{s}-abort.txt')
    if rc is None or hd is None or files is None:
        return key, 'ERROR', f'no {key}.rc, header-{s}-abort.tsv or files-{s}-abort.txt: not reached'
    wrong = [f'exit {rc}'] if rc != '0' else []
    want = {'version': '3', 'mark': 'none', 'base': base}
    wrong += [f'{k} {hd.get(k, "missing")}, not {v}' for k, v in want.items() if hd.get(k) != v]
    left = sorted(set(files.split()) & {'rebase.record', 'rebase.record.new'})
    if left:
        wrong.append(f'left: {" ".join(left)}')
    if 'copies.img' not in files.split():
        wrong.append('copies.img gone: the held cuts were not kept')
    if wrong:
        return key, 'FAILED', f'the abort: {"; ".join(wrong)}'
    return key, 'ok', f'exit 0, {rb.said(hd, "version", "mark", "base", "pending")}, no record, copies kept'


def judge_abort_serves(f, key, label, premise):
    if not ok_premise(premise):
        return key, 'ERROR', f'not reached: {premise[0]} reads {premise[1]}'
    w = rb.waited(f, label)
    if w is None:
        return key, 'ERROR', f'no {label}-wait.tsv'
    s, limit, st = w
    what = rb.said(st, 'upload_state', 'upload_eviction', 'upload_why')
    if s is None or st.get('upload_eviction') != 'stopped':
        return key, 'FAILED', f'no no_descent with eviction stopped in {limit} s after the abort: {what}'
    return key, 'ok', f'serves, no_descent {s} s on: {what}'


def judge_copyout(f, key, s, premise):
    if not ok_premise(premise):
        return key, 'ERROR', f'not reached: {premise[0]} reads {premise[1]}'
    rc = f.rc(f'{s}-copyout.rc')
    if rc is None:
        return key, 'ERROR', f'no {s}-copyout.rc'
    if rc != '0':
        return key, 'FAILED', f'the copy-out ended {rc}'
    return compare_files(key, f.sums(f'{s}-pool'), f.sums(f'{s}-copyout'), 'the copy-out')


FETCHED = re.compile(r'fetched (\d+) bytes of the old base [0-9a-f]{64} in this run')


def judge_rerun(f, key, premise):
    if not ok_premise(premise):
        return key, 'ERROR', f'not reached: {premise[0]} reads {premise[1]}'
    rc, err, out = f.rc(f'{key}.rc'), f.text(f'{key}.err'), f.text(f'{key}.out') or ''
    if rc is None or err is None:
        return key, 'ERROR', f'no {key}.rc or .err: not reached'
    if rc != '0':
        return key, 'FAILED', f'the re-run ended {rc}: {cc.flat(err)[-300:]}'
    m = FETCHED.search(out)
    return key, 'ok', 'the re-run ended 0' + (f', fetched {m.group(1)} bytes in this run' if m else '')


def judge_resumed(f, key, s, premise):
    """Before the re-run, the begun record it takes up (files-S-resume.txt)."""
    if not ok_premise(premise):
        return key, 'ERROR', f'not reached: {premise[0]} reads {premise[1]}'
    files = f.text(f'files-{s}-resume.txt')
    if files is None:
        return key, 'ERROR', f'no files-{s}-resume.txt: not reached'
    if 'rebase.record' not in files.split():
        # The keep was killed at its point (the premise): a record gone is
        # the daemon's state, not the rig's (the review of #287).
        return key, 'FAILED', 'killed at its point, and no rebase.record left for the re-run to take up'
    return key, 'ok', 'the re-run takes up the begun record'


def row_base(f, s):
    """The old base of the row S: its own volume's, header-S-stop.tsv."""
    hd = f.header(f'{s}-stop')
    return None if hd is None else hd.get('base')


def judge_kill_row(f, spec, point, phase):
    s = f'kx_{slug(point)}'
    base = row_base(f, s)
    waits = blocked(f, f'{s}_killed', offered=(kill_feature(point),))
    if waits:
        return [(k, waits[1], waits[2]) for k in kill_keys(point, phase)]
    killed = judge_killed(f, f'{s}_killed', f'{s}_kill', point)
    lines = [killed]
    if phase != 'done':
        lines.append(refusal(f, f'{s}_start', 13, spec.words.get('kx_start'), premise=killed, start=True))
    if phase in ('before_r3', 'abort'):
        waits = blocked(f, f'{s}_abort', offered=('abort',))
        if waits:
            lines += [(k, waits[1], waits[2]) for k in (f'{s}_abort', f'{s}_abort_serves', f'{s}_copyout')]
        else:
            abort = judge_abort(f, s, base, killed)
            serves = judge_abort_serves(f, f'{s}_abort_serves', f'{s}-abort', abort)
            lines += [abort, serves, judge_copyout(f, f'{s}_copyout', s, serves)]
    elif phase == 'r3_on':
        waits = blocked(f, f'{s}_abort', offered=('abort',))
        lines.append(waits or refusal(f, f'{s}_abort', 2, spec.words.get('kx_abort_past'), premise=killed))
    if phase == 'abort':
        return lines
    premise, stop = killed, f'{s}-stop-read'
    if phase == 'before_r3':
        # The abort's arm done, the re-run's arm on a fresh volume (S-r)
        # in the stop: the keep killed at the point there, and the re-run
        # takes up that begun record. Its bytes are S-r's at the stop.
        again = judge_killed(f, f'{s}_killed_again', f'{s}_kill2', point)
        resumed = judge_resumed(f, f'{s}_resumed', s, again)
        other = refusal(f, f'{s}_other_onto', 2, spec.words.get('kx_other_onto'), premise=resumed)
        lines += [again, resumed, other]
        premise, stop = resumed, f'{s}-r-stop-read'
    if phase == 'done':
        rerun = refusal(f, f'{s}_rerun', 12, spec.words.get('kx_again'), premise=killed)
    else:
        rerun = judge_rerun(f, f'{s}_rerun', premise)
    lines.append(rerun)
    lines.append(judge_reads_as(f, f'{s}_bytes', f'{s}-read', stop) if ok_premise(rerun) else
                 (f'{s}_bytes', 'ERROR', f'not reached: {rerun[0]} reads {rerun[1]}'))
    return lines


def k2_rule(f, prefix):
    """K2 failing on demand -> (wrongs, None) or (None, why not reached)."""
    lab = f'{prefix}k2'
    killed = rb.KILL_HOOK.search(f.text(f'{lab}_kill.err') or '')
    if killed is None or not killed.group(1).startswith('fetch') or f.rc(f'{lab}_kill.rc') != '137':
        return None, f'{lab}_kill was not killed by its hook at a fetch point'
    if f.rc(f'{lab}-removed.rc') != '0':
        return None, f'the old base was not removed ({lab}-removed.rc {f.rc(f"{lab}-removed.rc")})'
    rc, files, hd = f.rc(f'{lab}_rerun.rc'), f.text(f'files-{lab}.txt'), f.header(lab)
    if rc is None or files is None or hd is None:
        return None, f'no {lab}_rerun.rc, files-{lab}.txt or header-{lab}.tsv'
    names, wrong = set(files.split()), []
    if rc != '17':
        wrong.append(f'exit {rc}, not 17')
    if 'rebase.record' not in names:
        wrong.append('rebase.record gone')
    if 'copies.img' not in names:
        wrong.append('copies.img gone')
    if hd.get('mark') != 'begun':
        wrong.append(f'the header {hd.get("mark", "missing")}, not begun')
    return wrong, None


def judge_kkeep_kills(f, spec):
    lines = []
    waits = blocked(f, 'kx_matrix', fixed=(('the kill points (KILLS)', spec.kills),))
    if waits:
        lines.append(waits)
    else:
        ran = (f.text('kills.txt') or '').split()
        want = [p for p, _ in spec.kills]
        if ran != want:
            lines.append(('kx_matrix', 'ERROR', f'the course ran {" ".join(ran) or "nothing"}, not {" ".join(want)}'))
        else:
            lines.append(('kx_matrix', 'ok', f'{len(want)} points: {" ".join(want)}'))
        for point, phase in spec.kills:
            lines += judge_kill_row(f, spec, point, phase)
    fetch = next((p for p, _ in spec.kills or () if p.startswith('fetch')), None)
    key = 'kx_k2_old_base'
    waits = blocked(f, key, fixed=(('a fetch point among the kill points (KILLS)', fetch),),
                    offered=('kill:fetch',))
    if waits:
        lines.append(waits)
    else:
        wrong, why = k2_rule(f, '')
        lines.append((key, 'ERROR', f'not reached: {why}') if why else
                     (key, 'FAILED', '; '.join(wrong)) if wrong else
                     (key, 'ok', 'exit 17 with the record, the held copies and the begun header kept'))
    key = 'ctl_kx_copies_first'
    waits = blocked_plant(f, key, spec, 'copies_first') or blocked(f, key, fixed=(('a fetch point (KILLS)', fetch),),
                                                                   offered=('kill:fetch',))
    if waits:
        lines.append(waits)
    else:
        wrong, why = k2_rule(f, 'ctl-copies-first-')
        if why:
            lines.append((key, 'ERROR', f'not reached: {why}'))
        elif 'copies.img gone' in wrong:
            lines.append((key, 'CAUGHT', '; '.join(wrong)))
        elif not wrong:
            lines.append((key, 'FAILED', 'the planted run kept copies.img: the pin does not see the plant'))
        else:
            lines.append((key, 'ERROR', f'the planted run failed otherwise, not as the plant: {"; ".join(wrong)}'))
    return lines


# --- 4. kkeep-refuse. ---

def judge_no_space(f, spec):
    key = 'kr_no_space'
    waits = blocked(f, key, fixed=(("the dry run's lines (DRY_RUN)", spec.dry_run),))
    if waits:
        return waits
    fs = f.table('kr_no_space-fs.tsv')
    needed = rb.number(dry_run_figures(spec, f.text('kr_no_space-dry.out')).get('space_needed'))
    free = rb.number((fs or {}).get('free'))
    if needed is None or free is None:
        return key, 'ERROR', 'no free space in kr_no_space-fs.tsv or no space needed in kr_no_space-dry.out'
    if free >= needed:
        return key, 'ERROR', f'{free} bytes free, not under the {needed} needed: not reached'
    return refusal(f, key, 18, spec.words.get(key))


def judge_enospc(f, spec):
    key = 'kr_enospc'
    waits = blocked(f, key, fixed=(("the dry run's lines (DRY_RUN)", spec.dry_run),))
    if waits:
        return waits
    rc, files, hd = f.rc('kr_enospc.rc'), f.text('files-kr_enospc.txt'), f.header('kr_enospc')
    if rc is None or files is None or hd is None:
        return key, 'ERROR', 'no kr_enospc.rc, files-kr_enospc.txt or header-kr_enospc.tsv: not reached'
    # The premise: the filler left less room than the keep has to fetch
    # (run 49277216808: ext4's blocks kept for root gave it room, and the
    # keep ended 0).
    absent = rb.number(dry_run_figures(spec, f.text('kr_enospc-dry.out')).get('absent_bytes'))
    free = rb.number((f.table('kr_enospc-fs.tsv') or {}).get('free'))
    if absent is None or free is None:
        return key, 'ERROR', 'no free space in kr_enospc-fs.tsv or no absent bytes in kr_enospc-dry.out'
    if free >= absent:
        return key, 'ERROR', f'{free} bytes free, not under the {absent} absent: not reached'
    wrong = [f'exit {rc}, not 18'] if rc != '18' else []
    if 'rebase.record' not in files.split():
        wrong.append('rebase.record gone')
    if hd.get('mark') != 'begun':
        wrong.append(f'the header {hd.get("mark", "missing")}, not begun')
    if wrong:
        return key, 'FAILED', f'{"; ".join(wrong)} ({free} bytes free, {absent} absent)'
    return key, 'ok', f'exit 18, the record and the begun header kept ({free} bytes free, {absent} absent)'


def judge_abort_under_way(f, premise):
    """The agent's abort with a publish under way in its record: not refused (#286)."""
    key = 'kr_abort_under_way'
    if not ok_premise(premise):
        return key, 'ERROR', f'not reached: {premise[0]} reads {premise[1]}'
    rc, err = f.rc(f'{key}.rc'), f.text(f'{key}.err')
    hd, files = f.header(key), f.text(f'files-{key}.txt')
    if rc is None or err is None or hd is None or files is None:
        return key, 'ERROR', f'no {key}.rc, .err, header-{key}.tsv or files-{key}.txt: not reached'
    wrong = [] if rc == '0' and AGENT_OK in err else [f'exit {rc}: {cc.flat(err)[-200:]}']
    if hd.get('version') != '3' or hd.get('mark') != 'none':
        wrong.append(f'the header {rb.said(hd, "version", "mark")}, not version 3 with no mark')
    left = sorted(set(files.split()) & {'rebase.record', 'rebase.record.new'})
    if left:
        wrong.append(f'left: {" ".join(left)}')
    if wrong:
        return key, 'FAILED', f'the abort with a publish under way: {"; ".join(wrong)}'
    return key, 'ok', 'not refused: exit 0, the header version 3 with no mark, no record'


def refusal_premise(f, label):
    """The line a refusal of kkeep-refuse rests on: the lock taken, a publish left under way."""
    if label in LOCK_PREMISE:
        held = (f.text(LOCK_PREMISE[label]) or '').strip()
        return (label, 'ok', 'held') if held == 'held' else (label, 'ERROR', f'{LOCK_PREMISE[label]}: {held or "none"}')
    if label in UNDER_WAY:
        return rb.judge_under_way(f)
    return None


def judge_kkeep_refuse(f, spec):
    lines = []
    for label, (code, ran) in REFUSALS.items():
        premise = refusal_premise(f, label)
        if label == 'kr_no_space':
            lines.append(judge_no_space(f, spec))
        elif label == 'kr_abort_past':
            lines.append(blocked(f, label, offered=('abort',)) or refusal(f, label, code, spec.words.get(label), ran))
        elif label in AGENT_GATED:
            lines.append(blocked(f, label, offered=('agent:keep-local',))
                         or refusal(f, label, code, spec.words.get(label), ran, premise=premise))
        else:
            lines.append(refusal(f, label, code, spec.words.get(label), ran, premise=premise))
    lines.append(blocked(f, 'kr_abort_under_way', offered=('agent:keep-local', 'abort'))
                 or judge_abort_under_way(f, rb.judge_under_way(f)))
    lines.append(judge_enospc(f, spec))
    key = 'ctl_kr_refusal'
    waits = blocked_plant(f, key, spec, 'refuse')
    if waits:
        lines.append(waits)
    else:
        pre0, pre, post = (f.sums(f'ctl-refuse-{k}') for k in ('pre0', 'pre', 'post'))
        if None in (pre0, pre, post):
            lines.append((key, 'ERROR', 'no ctl-refuse-pre0, -pre or -post: not reached'))
        elif pre0 != pre:
            lines.append((key, 'ERROR', 'the directory was not at rest before the planted refusal: not reached'))
        else:
            changed = sorted(k for k in set(pre) | set(post) if pre.get(k) != post.get(k))
            lines.append((key, 'CAUGHT', f'changed: {" ".join(changed)}') if changed else
                         (key, 'FAILED', 'the planted refusal left every file as it was: the pin does not see it'))
    return lines


# --- 5. kkeep-rule. ---

def head_kept(f, prefix, approved):
    """(wrongs, None) or (None, why not reached): nothing uploaded and head still APPROVED."""
    st, after = f.status(f'{prefix}end-status.txt'), f.head(f'{prefix}row-after.txt')
    if st is None or after is None or approved is None:
        return None, f'no {prefix}end-status.txt, {prefix}row-after.txt or approved head'
    wrong = []
    if st.get('uploaded') != '0':
        wrong.append(f'uploaded {st.get("uploaded", "missing")}')
    if after != approved:
        wrong.append(f'head {after[:16]}, not the approved {approved[:16]}')
    return wrong, None


def judge_kkeep_rule(f, spec):
    h = f.head('h-moved.txt')
    keep = judge_kept(f, 'ru_keep', 'ru_keep', ('h', 'ok' if h else 'ERROR'))
    moved = rb.judge_moved(f, 'ru', 'ru_moved', h) if ok_premise(keep) else ('ru_moved', 'ERROR', 'not reached')
    lines = [keep, moved]
    h2 = f.head('ru-moved.txt') if moved[1] == 'ok' else None
    w = rb.waited(f, 'ru')
    if h2 is None:
        lines.append(('ru_stops_again', 'ERROR', 'not reached: ru_moved'))
    elif w is None:
        lines.append(('ru_stops_again', 'ERROR', 'no ru-wait.tsv'))
    else:
        s, limit, st = w
        why = st.get('upload_why', '')
        what = rb.said(st, 'upload_state', 'upload_eviction', 'uploaded', 'upload_why')
        if s is None or st.get('upload_eviction') != 'stopped' or st.get('uploaded') != '0' \
                or not why.startswith(rb.NO_CUT_WHY) or f'head {h2[:16]}' not in why:
            lines.append(('ru_stops_again', 'FAILED', f'not stopped again with nothing uploaded in {limit} s: {what}'))
        else:
            lines.append(('ru_stops_again', 'ok', f'no_descent {s} s on: {what}'))
    k = f.table('ru-kill.tsv') or {}
    rolled = f.head('ru-rolled.txt')
    if h2 is None or f.rc('ru2_keep.rc') != '0':
        ready = ('ru_ready', 'ERROR', f'the keep onto the moved head ended {f.rc("ru2_keep.rc")}')
    elif k.get('status') != '137' or k.get('how') != 'hook' or rb.HOOK_LINE not in (f.text('serve-ru.log') or ''):
        ready = ('ru_ready', 'ERROR', f'the serve was not killed by its hook at swap:1: {k}')
    elif rolled != h2 or f.head('ru-killed-row.txt') in (None, h2):
        ready = ('ru_ready', 'ERROR', f'head was not moved by the kill and rolled back to {h2[:16]}')
    else:
        ready = ('ru_ready', 'ok', f'killed at swap:1, head rolled back to the approved {h2[:16]}')
    lines.append(ready)
    if ready[1] != 'ok':
        lines += rb.not_reached(('ru_head_moved', 'ru_head_kept'), 'ru_ready')
    else:
        w = rb.waited(f, 'ru2')
        if w is None:
            lines.append(('ru_head_moved', 'ERROR', 'no ru2-wait.tsv'))
        else:
            s, limit, st = w
            what = rb.said(st, 'upload_checked', 'uploaded', 'upload_state')
            ok = s is not None and st.get('upload_checked') == 'head_moved' and st.get('uploaded') == '0'
            lines.append(('ru_head_moved', 'ok' if ok else 'FAILED',
                          f'{s} s on: {what}' if ok else f'no head_moved with nothing uploaded in {limit} s: {what}'))
        wrong, why = head_kept(f, 'ru2-', h2)
        lines.append(('ru_head_kept', 'ERROR', why) if why else ('ru_head_kept', 'FAILED', '; '.join(wrong)) if wrong
                     else ('ru_head_kept', 'ok', f'nothing uploaded, head still {h2[:16]}'))
    return lines


# --- 6. kkeep-cost. ---

COST_KEYS = ('cuts', 'uploaded', 'uploaded_whole', 'upload_found_committed', 'upload_committed_gone',
             'upload_committed_kept', 'cuts_replaced', 'cuts_abandoned', 'cuts_held')


def balance(st):
    """The store's balance of its cuts (status.rs, offset 968) -> (taken, accounted) or None where a key is
    missing: cuts, and uploaded + found - gone - kept + replaced + abandoned + held."""
    n = {k: rb.number(st.get(k)) for k in COST_KEYS}
    if None in n.values():
        return None
    return n['cuts'], (n['uploaded'] + n['upload_found_committed'] - n['upload_committed_gone']
                       - n['upload_committed_kept'] + n['cuts_replaced'] + n['cuts_abandoned'] + n['cuts_held'])


def judge_cost_row(f, spec, row):
    st, tm = f.status(f'{row}-status.txt'), f.table(f'{row}-time.tsv')
    size = COST_SIZE[row.split('_')[1]]
    lines = []
    if st is None or tm is None:
        lines.append((row, 'ERROR', f'no {row}-status.txt or {row}-time.tsv: not run'))
    elif rb.number(tm.get('stop_s')) != COST_STOP_S or rb.number(tm.get('size_bytes')) != size:
        lines.append((row, 'ERROR', f'stopped at {tm.get("stop_s")} s on {tm.get("size_bytes")} bytes, not '
                                    f'{COST_STOP_S} s on {size}'))
    else:
        b = balance(st)
        if b is None:
            lines.append((row, 'ERROR', f'the status lacks a key of {" ".join(COST_KEYS)}'))
        else:
            landed = 'landed' if (rb.number(st.get('uploaded_whole')) or 0) > 0 else 'not landed'
            bal = 'balances' if b[0] == b[1] else f'does not balance ({b[1]} accounted, read while ' \
                                                  f'{st.get("upload_state", "?")})'
            lines.append((row, 'INFO', f'the first whole cut {landed} in {COST_STOP_S} s; cuts taken {b[0]}, '
                                       f'{rb.said(st, "uploaded", "cuts_replaced", "cuts_abandoned", "cuts_held")}: '
                                       f'{bal}; {rb.said(st, "upload_blocks", "cache_overshoot_max")}'))
    key = f'{row}_batches'
    waits = blocked(f, key, fixed=(('the batch line (BATCH_LINE)', spec.batch_line),))
    if waits:
        lines.append(waits)
    else:
        err = f.text(f'{row}_keep.err')
        lines.append((key, 'ERROR', f'no {row}_keep.err') if err is None else
                     (key, 'INFO', f'{len(re.findall(spec.batch_line, err, re.M))} batches'))
    return lines


def judge_kkeep_cost(f, spec):
    return [ln for row in COST_ROWS for ln in judge_cost_row(f, spec, row)]


# --- The courses. ---

def expected(name, spec):
    """The course's lines, in order, each with what a working daemon reads once nothing waits."""
    if name == 'kkeep':
        keys = ('kk_stop', 'kk_moved', 'kk_dry_run', 'kk_keep', 'kk_header', 'kk_dropped', 'kk_read',
                'ctl_kk_head_differs', 'kk_files', 'kk_snapshot', 'kk_scrub', 'kk_first_whole', 'kk_parent',
                'kk_h_reachable', 'kk_nodeb', 'ctl_kk_base_early')
    elif name == 'kkeep-blocks':
        keys = ('kb_bound', 'kb_moved', 'kb_blocks', 'kb_first_cut', 'kb_keep') + tuple(
            f'kb_{n}' for n in BLOCK_NAMES) + (
            'kb_rest', 'kb_after_evict', 'ctl_kb_base_early', 'ctl_kb_evict_early')
    elif name == 'kkeep-kills':
        rows = tuple(k for p, ph in spec.kills or () for k in kill_keys(p, ph))
        keys = ('kx_matrix',) + rows + ('kx_k2_old_base', 'ctl_kx_copies_first')
    elif name == 'kkeep-refuse':
        keys = tuple(REFUSALS) + ('kr_abort_under_way', 'kr_enospc', 'ctl_kr_refusal')
    elif name == 'kkeep-rule':
        keys = ('ru_keep', 'ru_moved', 'ru_stops_again', 'ru_ready', 'ru_head_moved', 'ru_head_kept')
    elif name == 'kkeep-cost':
        return tuple((k, 'INFO') for row in COST_ROWS for k in (row, f'{row}_batches'))
    else:
        raise RigError(f'not a course of cache-keep-record.sh: {name}')
    return tuple((k, 'CAUGHT' if k.startswith('ctl_') else 'ok') for k in keys)


JUDGES = {'kkeep-blocks': judge_kkeep_blocks, 'kkeep-kills': judge_kkeep_kills,
          'kkeep-refuse': judge_kkeep_refuse, 'kkeep-rule': judge_kkeep_rule, 'kkeep-cost': judge_kkeep_cost}


def judge(name, rdir, size, rep, node_b=None, spec=None):
    spec = spec or Spec()
    want = [k for k, _ in expected(name, spec)]
    f = Facts(rdir, size)
    if not os.path.isdir(f.cdir):
        raise RigError('no DIR/k: the course left nothing')
    course = (f.text('course.txt') or '').strip()
    if course != name:
        raise RigError(f'course.txt says {course!r}, not {name}')
    gate = blocked(f, 'gate', offered=GATE)
    if gate:
        lines = [(k, gate[1], gate[2]) for k in want]
    elif name == 'kkeep':
        lines = judge_kkeep(f, spec, node_b or real_node_b, rdir)
    else:
        lines = JUDGES[name](f, spec)
    got = [k for k, _, _ in lines]
    if sorted(got) != sorted(want):
        raise RigError(f'the check\'s lines are not the course\'s: {sorted(set(got) ^ set(want))}')
    order = {k: i for i, k in enumerate(want)}
    lines = new_keys_wait(f, spec, lines)
    for line in sorted(lines, key=lambda x: order[x[0]]):
        rep.put(*line)
    for p, what in cc.read_verdicts(f.text('verdicts.tsv') or ''):
        rep.put(f'course_{p}', 'FAILED', what)
    err = f.text('rig-error.txt')
    if err is not None:
        rep.put('rig_error', 'ERROR', err.strip())


def real_node_b(rdir):
    import nodeb_check
    return nodeb_check.NodeB(rdir, None)


def main(node_b=None):
    if len(sys.argv) == 4 and sys.argv[1] == '--header':
        return header_main(sys.argv[2], sys.argv[3])
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir = sys.argv[1], os.path.abspath(sys.argv[2])
    t0 = time.monotonic()
    rep = cc.Report(name)
    try:
        if name not in COURSES:
            raise RigError(f'not a course of cache-keep-record.sh: {name}')
        if not sys.argv[5].isdigit():
            raise RigError(f'DEV_BYTES is not a number: {sys.argv[5]!r}')
        judge(name, rdir, int(sys.argv[5]), rep, node_b)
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
