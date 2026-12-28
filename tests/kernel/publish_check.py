#!/usr/bin/env python3
"""The channel rig's check (M2.T3, the daemon's publish; design §5.2, "A
snapshot is published by a cut of the pool's present history", and §5.4).

Usage: publish_check.py NAME DIR LOG BASE DEV_BYTES [LOG_DEVICE_IMAGE]

Called by tests/kernel/cut-record.sh as its CUT_CHECK after each of the
publish courses (pplain, prewind, prewindf, prewindc, pkill, pkillman,
pkillpub, pchannel, passist, ptrim, ptrimnw, ptrimkd, plist, plistnc,
pback, pbacknc, pretire, pkillret), recorded through the
daemon with its uploads (CUT_UPLOAD=1). LOG is the daemon's request log;
BASE is `-`. Environment: as nodeb_check.py's
(SKZ_NODEB, SKZ_S3_ENDPOINT, SKZ_S3_BUCKET and the keys). The volume in
object storage is `cut-NAME`.

What the course left in DIR:
- ends.tsv: LABEL and the answer the agent had (publish_agent.py: a
  flow's end, or one request's answer; `none (exit N)` where none came);
- published.tsv: each publish asked that is to be judged as published,
  as publish_agent.py writes it (T, the G asked, A, S, C, the manifest's
  path, the snapshot's createtxg); the last line of a name is the
  request its publish answers;
- agent.tsv: every request and its answer, with the monotonic clock;
- requests.tsv: the daemon's request log (its `cut` lines);
- status.txt and the course's own status files;
- T-between.txt: node B's `snap-row` between a kill and the next
  instance's answer, where the course takes one; kill.tsv, the killed
  daemon's exit status, and serve.log, its stderr, which names the hook
  that killed it (pkillman, pkillpub, pkillret);
- refs-after.txt (pretire): node B's `refs` after e1's retire;
- k1-before.txt (pkillret): node B's `snap-row` of k1 once it is done
  and before its retire;
- rewind-row.txt (prewind), tw-row.txt and tw-status.txt (pkill): node
  B's `row` and the daemon's status at the course's premise;
- rewind-top.txt (prewind): the group of the daemon's newest cut before
  the rewind, from `cuts` (the abandoned history's top);
- marks.tsv (ptrim, ptrimnw, ptrimkd): the rig's marks on the request
  log's clock; PHASE-txg, PHASE-top.txt, PHASE-status.txt,
  PHASE-after-status.txt, a-holed-row.txt, b-down-status.txt and
  b-rewound-status.txt (cut-record.sh's ptrim_* say when each is read);
  serve.log, which names a plant;
- back-top.txt, back-labels.txt, back-status.txt, back-after-status.txt
  and back-list.txt (plist, plistnc, pback, pbacknc; cut-record.sh's
  back_rewind says when each is read);
- rewind-f.txt (prewindf): what was zeroed of the newest group's root
  block, and `imported with -F` or `-FX` (on the daemon -F alone is
  refused: the labels' config is of the damaged group);
- channel-status.txt and socket-mode.txt (pchannel): the status after
  the channel's requests, whose counts (COUNTS) must be exact, and the
  socket's mode before the rig widened it for the peer, which must be
  600;
- assist.tsv (passist): each of the agent's assists (publish_agent.py
  --assist); accepted.tsv, the pool's newest group that wrote when each
  publish was accepted and when its end was read, by the kstat;
  a2-status-before.txt and a2-status-after.txt, the status around a2's
  publish; and a2-txgs.txt, the pool's txgs kstat after it.

Each answer must be one the table EXPECTED allows for its label, in the
course's own words: a label with an answer outside the table is a
verdict against the daemon (exit 1), and a label the course did not
leave is the rig's error (exit 2). For each name the course published
(PUBLISHED), node B (skyzfs-nodeb snap-row, which decodes the row
itself) must find:

- the ref `snap/T`, on the commit the `done` answer named;
- the row `skyzfs/snap/T` of version 1, on that same commit, naming a
  cut of the state asked, counted after C, of group G or later: a cut
  of a group below G is never what `snap/T` names (the lead's addition
  to P1);
- the ZFS manifest the row names, of the row's length and hash, and the
  bytes the agent sent;
- in the request log, that cut's `cut` line (its number and group) as
  one that opens as itself;
- and the snapshot itself: node B's stages (nodeb_check.Verifier: refs,
  content, import, snapshot, mount, files, copies) on `snap/T`, with
  the agent's manifest as the files and digests to find.

Rule (R) (M2.6a): a request asked with a count from before a take-over
(pkill, pkillman, pkillpub) or from below the top of a rewind's
abandoned groups (prewind) is answered `refused rewound`, and the
courses pin it; asked anew with a count read then, as the agent's
AskAnew asks, it is published. After a kill that ask may be refused
`rewound` once more, by the kill's timing (MARKED), and is then asked
anew once, never twice. p1 asked anew is refused `taken` (what
landed before the kill was carried by a cut counted before the new
count), and `look p1` then names the commit of snap/p1: for p1 the
`snap` answer of the look stands in for `done` above.

`look` (M2.6a; LOOKS): its `snap` answer for a name published must name
the row node B read (its commit, state, cut, group and manifest), and
for a name never published it must be `absent` (pplain's t5 and t3,
prewindf's f1 once ended, prewindc's c1 once withdrawn, pkill's tw once
withdrawn).
With object storage down it must be `refused store` or `refused
no-answer`, never `absent` (prewind's r1-look).

`retire` (M2.7b-1, control protocol 3; pretire, pkillret): asked with a
commit that `snap/T` does not name, it is refused `other`, naming the
one it does (pin_e1_other_names_its_own), and `snap/T` is left as it
was (pin_e1_kept); with its own, `retired`, and then `look` reads
`absent`, node B finds no ref and no row (ABSENT) and its listing of
the refs has no `snap/T` and still the other snapshot's
(pin_e1_not_listed), which node B then reads in full. Asked again, or
for a name never published, it is `gone`. `progress` reads `done` on
the snapshot's commit while it is published, and `unknown` once it is
retired, as for a name never asked (the outcome is let go, #175's D4;
pin_progress_commits and EXPECTED). A retire of a name whose publish
pends is refused `asked` (e3, then withdrawn). Killed once its
transaction has landed (pkillret: `--kill-at-upload retire:1`), the
next instance answers the same retire `gone`. Node B reads snap/k1 on
its commit before the retire (pin_k1_there_before_the_retire) and
neither its ref nor its row between the kill and the take-over
(pin_k1_retired_whole): the hook's line is printed only once the
transaction landed, and one transaction deletes both, so either left,
torn or whole, is a verdict and not the rig's error. The request log's
`retire` lines, by instance, must be RETIRES: the killed instance wrote
none for k1. Each line must name the commit asked (` commit=H`, since
M2.7b-2) and, after `refused other`, the one snap/T named (` found=H2`);
a line that names no commit, a daemon's from before M2.7b-2, is wrong.

A trim, then `zpool import -T` back to a group before it (ptrim, M4.T0;
docs/skyzfs-m4-discard-plan.md, "A rewind makes the next cut whole"):
the rewound pool may need blocks the trim discarded, whose content is
still on the volume (a discard changes nothing in the store), so the
first cut after the rewind must be whole and carry them. Phase a commits
the trim's holes before the rewind (premise_q1_hole_committed: node B's
row, read before the export, at or past the first cut after the trim);
phase b holds the trim's discards through it, object storage down from
before the trim until the rewound pool is at the abandoned top
(premise_q2_held_through_the_rewind: `uploaded` the same in the three
statuses, a cut held). The case's blocks (trim_case,
premise_T_trimmed_blocks) are those the request log shows written while
the phase's files were (marks PHASE-begin and PHASE-end, the `applied` lines' hashes), discarded whole before the
rewind (PHASE-rewind) and not written or discarded again up to the
published cut. The rewound pool goes up to the abandoned top a group at
a time (premise_T_no_group_passed_over), since a cut that passes over an
abandoned group is whole again and would mend what the rewind's own whole
cut left out. In phase a a cut counted while rows.tsv shows nothing of the
rewound history committed is not one of them (passed_over); where there is one,
as in pback, the premise's line names it, and T's content does not show
that the rewind's first cut was whole. For each name T published after a rewind: node B's
stages with zdb first (pin_T_nodeb), the case's blocks as written in
node B's image (pin_T_trimmed_as_written), a whole cut uploaded after
the rewind (pin_T_whole_after_rewind, `uploaded_whole` in PHASE-status.txt
and PHASE-after-status.txt), and snap/T's cut above the abandoned top
(pin_T_above_top, PHASE-top.txt). Its controls, each a plant of
`serve --plant` on its own setup and serve (premise_plant, serve.log):
ptrimnw runs phase a with `rewind-not-whole` and ptrimkd phase b with
`rewind-keeps-d`; their three lines are `ctl_PLANT_nodeb`, `_trimmed`
and `_whole`, CAUGHT or SAME as TRIM_CONTROLS says, and a line that
differs fails the run. No sweep runs: sweeps are opt-in (`serve
--sweep`, #313).

An import that goes back by one group (plist, pback; design §5.2, "An
import that goes back is known by what it reads"): the first group that
`zpool import -T N-1` writes is above every group before it, so the
groups' numbers do not show it (premise_back_numbers_do_not_show_it, from
the cut lines), and the daemon must know it by what the import read: a
publish that waits is ended `refused rewound` (pin_answer_l1-end,
pin_answer_w1-end) and an import that read an older state's root is
counted (pin_back_counted, `cut_back_older`). The kernel's side is read
from the request log apart from the daemon's judgement
(import_reads.py): from the mark back-rewind to that import's end, its
first cut or its mark session-K-ready, the first root block read that is
not the newest state's was that of group N-1
(premise_back_read_the_older_root).
In plist a listing by `zpool import` comes just before
(premise_back_listed, and in the request log a pass that read the newest
root), and the pool as rewound uploads a whole cut (pin_back_whole) and
publishes l2. In pback files are trimmed after the import and the pool
then goes back to N, which reaches them: ptrim's lines for phase a judge
q1, published there, and that import is counted too
(pin_back_return_counted), and read the root of N (DIR/a-txg) between the
mark a-rewind and its own end (premise_back_return_read_the_older_root). Their controls, plistnc and pbacknc (`serve
--plant no-import-check`), must differ (`ctl_no-import-check_*` CAUGHT):
the publish waits on, and nothing is counted. pbacknc's three trim lines
are SAME (TRIM_CONTROLS): a trim takes more than one group, so the import
back writes a group already seen, and the numbers show that one.

A publish waiting for its cut across a rewind import (prewindf: the
newest group's root block zeroed, then `zpool import -F`, which on this
pool takes -FX) is ended by rule (R): its progress reads `refused
rewound`, and the request log's first end of f1 says so after the
rewind cut (pin_f1_ended_after_the_rewind_cut). That is all prewindf
pins: the mark ends a waiting publish. f1 is asked with G far above
its snapshot's, so no daemon that honours G could publish it in either
history, and pin_f1_absent cannot fail for one (#141's review, D-c).
Its control, prewindc (#141's review, S1), is the same course with
nothing zeroed and a plain import: its groups go on above the ones
before, so no cut is marked, and c1 must still wait a minute of syncs
later (`pending after`). A daemon that ended every waiting publish at
an import, whatever its groups, passes prewindf and fails here.

The agent's assist (passist; M2.6b2's `Zfs::assist`, #144; M2.T5's stage
0): on an idle pool, `zfs set skyzfs:assist=V` with a V not set before,
then `zpool sync`, at the pace the lead decided on #144: from 10 s after
the acceptance, three a second apart, then one every 10 s, with nothing
written to the pool. Every assist must have brought the pool's newest
group that wrote past where it was (pin_assist_writes_a_group, on the
kernel: the txgs kstat before the set and after the sync, counting only
groups committed with `nwritten` above 0; ZFS 2.4 also commits groups
that write nothing and no uberblock, which are no cut). a1, asked with G
five above its snapshot's, must be done (on a cut of a group an assist
wrote: obs_a1_cut). a2 can never be carried: 70 s of assists is the
pace's figures (obs_assist_pace: the assists, the groups that wrote over
them, and those that wrote nothing, from a2-txgs.txt, the cuts the
daemon counted between the first and the last, and the uploads between
the statuses around a2's publish), and is then withdrawn and must be
`absent`. The premises rest on accepted.tsv, assist.tsv and the kstat,
never on how long the daemon answered `pending` (#145's review, F1):
- premise_a1_needed_the_assist: when a1 was accepted the pool had not
  written group G. If it wrote G by a1's end, one of a1's assists took
  it across G, and every group at or above G that wrote by the end was
  an assist's (a1 carried by a group no assist wrote is the rig's error:
  G1). Groups below G carry nothing, and one may write after the
  acceptance that no assist wrote: the snapshot's hold logs its history,
  which the txg timeout writes about 5 s later (passist's first run at
  9bac3dd, group 17 for G 20). If it had not, nothing could
  carry a1: an end other than `pending` is the daemon's, which the pins
  judge, and `pending` means the assists never took the pool to G, the
  rig's error. a1 refused before it was accepted makes no case: its pin
  judges it.
- premise_a1_ and premise_a2_assists_at_the_decided_pace: floors only.
  The first assist at least A (the agent's wait, accepted.tsv) after
  its acceptance, the next ASSIST_BURST - 1 each at least the agent's
  1 s pause after the end of the one before, the rest at least 0.95 A
  apart (G2; the next look's S2). A ceiling is no premise: a slow
  runner would make it flaky. obs_assist_gap_over_3x (INFO) lists each
  gap over 3 times its decided value, the end of a publish that ended
  `pending` included (the lead's answer to the next look's S1).
- premise_a2_assisted: at least two assists of a2, read only when a2
  ended `pending after`; another end is the daemon's, pin_answer_a2
  judges it, and obs_assist_pace is NA.
A status around a2 without `uploaded` or `upload_blocks` leaves the
pace's upload figures out and says so (F2): the line is INFO.

A stall's eight asks and its abandon are left to the agent's fakes: on
a real daemon a stall needs a cut that is not counted while the assist
writes groups, and no hook makes one (the lead, M2.T5's plan).

For each name in ABSENT, node B must find neither the ref nor the row.
A premise (a `premise_` line) that does not hold means the course did
not make the case it is there for: the rig's error, not a verdict. A
premise rests on what the rig and the kernel did (the request log's
cut lines, the place of a request in it, the agent's own records, the
pool), never on the daemon's answer to the request the course judges:
a daemon that does not refuse, end or withdraw as the course asks fails
a pin (exit 1), not a premise (#141's review, B2).

The premises that make two courses test what they are for (the review
of #139):
- prewind: a cut counted after the first ask's C, of group G or later,
  that opens only as a rewind, was committed after that ask (node B's
  row read after the store came back, DIR/rewind-row.txt, and that
  cut's `cut` line), and r1 was not made by an earlier one that opens
  as itself. And the ask came after a ground of rule (R) in the request
  log: a cut counted after the first C whose group is not above the
  groups of the instance's cuts before it, ahead of the line of r1's
  first ask, whatever it was answered (pin_answer_r1 judges the
  answer). r1 asked anew
  must then be made by a cut above the top (DIR/rewind-top.txt;
  pin_r1_above_top) that opens as itself (pin_r1_cut).
  What the course pins is rule (R) at the ask (pin_answer_r1) and the
  way out past the top. Under rule (R) r1 is refused before the
  rewind-only cut is committed, and no publish can wait across such a
  cut, so the course does not test "opens as itself" with a publish
  waiting: that rests on the unit tests of skyzfs-upload's publish and
  on the cut rig, which judges each cut's opening against the kernel
  (#140's review, N1).
- prewindf: the import was made with -F or -FX after the newest
  group's root block was zeroed (DIR/rewind-f.txt), and a cut counted
  after f1's C whose group is not above the groups of the instance's
  cuts before it was counted while f1 could still wait: before f1's
  expiry, counted from the agent's send in agent.tsv on the request
  log's clock (so a course whose f1 expired first is the rig's error,
  and not a daemon that did not end it).
- prewindc: cuts were counted after c1's C once the import had returned
  (the rig's mark session-2-ready, on the log's clock) and before the
  line of c1's withdrawal, whatever it answered, and no cut after C
  before that line is a ground of rule (R): the import was no rewind.
- passist (the agent's marks in accepted.tsv, its assists in
  assist.tsv, and the kstat; never the daemon's answers): when a1 was
  accepted the pool had not written G; if it wrote G by a1's end, an
  assist of a1 took it across G and every group from G on that wrote
  was an assist's; if it had not, a1 did not end `pending`; a1 refused
  before its acceptance makes no case. Each publish's assists kept the
  decided pace, floors only (premise_a1_ and premise_a2_assists_at_the_
  decided_pace); obs_assist_gap_over_3x shows the ceilings. a2, if it
  ended `pending after`, was assisted at least twice; a2-txgs.txt
  reaches back over the course's groups.
- pkill: the instance that answered tw's withdrawal, whatever it
  answered (pin_answer_tw-withdraw judges that), then counted cuts
  of tw's G or later that open as itself, and committed one
  (DIR/tw-row.txt): had the withdrawal left tw queued, that commit would
  have made it. Its status then (DIR/tw-status.txt) must count the
  withdrawal and nothing pending or published (a pin on the server).

Controls (pplain only; each must FAIL where it is put, or the run
fails): `ctl_below`, the published row judged against a G one above its
group; `ctl_commit`, against a done commit with its first digit changed;
`ctl_files`, node B's stages against the manifest with one digest
changed, which must be caught at the files.

`pin_watcher_reads`: the watcher beside the daemon (cut_watch.py,
node B's side of the uploads) ended with no VERDICT line in watch.log:
node B read the content of every cut it found at head (review of #139).
A watcher's ERROR line, or a watch.log with no line, is the rig's error
(#143's review, G3).

Each line says what it rests on: `kernel and server` (node B's import of
what the daemon published), `server` (the daemon's answers and what it
put in object storage), `rig` (a premise of the course), or `check`
(a control: only that the check catches what it should).

results.tsv gets the lines (KEY, VERDICT, DETAIL), which cut_summary.py
prints. Exit 0: every line holds. Exit 1: a verdict. Exit 2: the rig's
own error, which is also what any exception ends in.
"""
import hashlib
import os
import re
import shutil
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cut_daemon_check  # noqa: E402
import import_reads  # noqa: E402
import nodeb_check  # noqa: E402
import publish_agent  # noqa: E402
from cut_check import RigError  # noqa: E402

COURSES = ('pplain', 'prewind', 'prewindf', 'prewindc', 'pkill', 'pkillman', 'pkillpub', 'pchannel', 'passist',
           'ptrim', 'ptrimnw', 'ptrimkd', 'plist', 'plistnc', 'pback', 'pbacknc', 'pretire', 'pkillret')

# How the first try at asking T anew after a kill ended (cut-record.sh's
# pland), where that was not T's end: a kill between an uberblock and its
# flush makes the next instance mark the first cut it counts, and an ask
# made before that cut is refused `rewound` once. Asked anew once more, it
# must end as the table says: a second refusal is T's end, and a failure.
MARKED = ('none', 'refused rewound')

# label -> the answers allowed, each a prefix of the answer line.
EXPECTED = {
    'pplain': {
        't1': ('done ',),
        't1-again': ('accepted',),            # asking twice is asking once
        't1-again-end': ('done ',),
        't1-look': ('snap ',),                # the row of snap/t1 (LOOKS)
        't1-other': ('accepted',),            # another manifest: answered with no I/O
        't1-other-end': ('refused taken',),   # then looked up: snap/t1 names another
        't2': ('done ',),                     # --twice
        'att': ('refused attachment',),
        'state': ('refused state',),
        't4': ('done ',),                     # G asked 20 above the snapshot's
        't5': ('expired',),
        't5-look': ('absent',),               # expired: never made
        't3-look': ('absent',),               # never asked validly
        't7': ('pending after',),
        't7-other': ('refused asked',),       # pending with other parameters
        't7-withdraw': ('withdrawn',),
        't7-again': ('accepted',),            # withdrawn, then asked anew
        't7-end': ('done ',),
    },
    # Rule (R) (M2.6a): a request asked with a count from before a
    # take-over or a rewind is refused `rewound`; asked anew with a count
    # read then, it is published.
    'prewind': {
        'r1': ('refused rewound',),           # the snapshot's and hold's cuts open only as a rewind
        'r1-look': ('refused store', 'refused no-answer'),  # object storage down: never `absent`
        'r1-anew': ('accepted',),             # past the abandoned top, a count read then
        'r1-end': ('done ',),
    },
    # A rewind import (`zpool import -F`, else -FX) while f1 waits for
    # its cut: the mark ends it.
    'prewindf': {
        'f1': ('pending after',),
        'f1-end': ('refused rewound',),
        'f1-look': ('absent',),
    },
    # Its control (#141's review, S1): a plain import marks no cut, and c1
    # still waits a minute of syncs later.
    'prewindc': {
        'c1': ('pending after',),
        'c1-end': ('pending after',),
        'c1-withdraw': ('withdrawn',),
        'c1-look': ('absent',),
    },
    'pkill': {
        'tw': ('pending after',),
        'tw-withdraw': ('withdrawn',),
        'tw-look': ('absent',),               # withdrawn, with a cut past its G committed
        'tk': ('pending after',),
        'tw-after': ('withdrawn', 'unknown'),  # never done, with whatever commit
        'tk-after': ('unknown',),             # pending publishes are in memory
        'tk-again': ('refused rewound',),     # the new instance's count at its start is a mark
        'tk-anew': ('accepted',),
        'tk-marked': MARKED,
        'tk-end': ('done ',),
        'tw-last': ('withdrawn', 'unknown'),
    },
    'pkillman': {
        # The daemon killed itself under the agent: no answer, or the
        # next instance's to its last look (it does not know m1).
        'm1': ('none ', 'unknown'),
        'm1-after': ('unknown',),
        'm1-again': ('refused rewound',),
        'm1-anew': ('accepted',),
        'm1-marked': MARKED,
        'm1-end': ('done ',),
    },
    'pkillpub': {
        'p1': ('none ', 'unknown'),
        'p1-after': ('unknown',),
        'p1-again': ('refused rewound',),
        'p1-anew': ('accepted',),
        'p1-marked': MARKED,
        # The lookup finds what landed, on a cut counted before the new
        # count: not this request's, so `taken`; the look reads the row.
        'p1-end': ('refused taken',),
        'p1-look': ('snap ',),
    },
    # The agent's assist on an idle pool (#144): a1 is carried by the
    # groups it writes; a2 never can be, and is withdrawn after a minute.
    'passist': {
        'a1': ('done ',),
        'a2': ('pending after',),
        'a2-withdraw': ('withdrawn',),
        'a2-look': ('absent',),
    },
    # Retiring a published snapshot (M2.7b-1): with another commit it is
    # refused and kept; with its own it is retired; asked again, `gone`,
    # as for a name never published.
    'pretire': {
        'e1': ('done ',),
        'e2': ('done ',),
        'e1-other': ('refused other',),       # e2's commit: snap/e1 names another
        'e1-kept': ('snap ',),                # and is left as it was
        'e1-progress': ('done ',),            # on its commit (pin_progress_commits)
        'e1-retire': ('retired',),
        'e1-look': ('absent',),
        'e1-progress-after': ('unknown',),    # the outcome let go with the snapshot
        'e2-progress': ('done ',),            # and e2's kept
        'e1-again': ('gone',),                # a retire that landed, asked again
        'e9': ('gone',),                      # never published
        'e3': ('pending after',),             # G far above: pends
        'e3-retire': ('refused asked',),      # a publish of the name pends
        'e3-withdraw': ('withdrawn',),
    },
    # The daemon killed itself once the retire's transaction landed: no
    # answer; the next instance answers the same retire `gone`.
    'pkillret': {
        'k1': ('done ',),
        'k1-retire': ('none ',),
        'k1-again': ('gone',),
        'k1-look': ('absent',),
    },
    # A trim, then `zpool import -T` before it (M4.T0): past the abandoned
    # top, each name is published by the present history. The controls
    # publish as the daemon as built does: their plants change what the
    # cuts hold, not the channel's answers.
    'ptrim': {
        'q1': ('done ',),                     # after phase a's rewind (the trim's holes committed)
        'q2': ('done ',),                     # after phase b's (its discards held, the store down)
    },
    'ptrimnw': {'q1': ('done ',)},
    'ptrimkd': {'q2': ('done ',)},
    # Back by one group (design §5.2): the publish that waits is ended by
    # what the import read. The controls' second answers are judged by
    # ctl_no-import-check_refused.
    'plist': {'l1': ('pending after',), 'l1-end': ('refused rewound',), 'l2': ('done ',)},
    'plistnc': {'l1': ('pending after',), 'l1-end': ('pending after', 'refused rewound'), 'l2': ('done ',)},
    'pback': {'w1': ('pending after',), 'w1-end': ('refused rewound',), 'q1': ('done ',)},
    'pbacknc': {'w1': ('pending after',), 'w1-end': ('pending after', 'refused rewound'), 'q1': ('done ',)},
    'pchannel': {
        'nu': ('refused no-upload',),
        'version': ('refused version',),
        'malformed': ('refused malformed',),
        'name': ('refused name',),
        'peer': ('refused peer',),
        'hungup': ('hung up',),               # the stand-in's own word: nothing came back
        'cuts': ('cuts ',),
    },
}
# The names published -> the label whose `done` (or, for p1, `look`'s
# `snap`) names their commit.
PUBLISHED = {
    'pplain': {'t1': 't1', 't2': 't2', 't4': 't4', 't7': 't7-end'},
    'prewind': {'r1': 'r1-end'},
    'prewindf': {},
    'prewindc': {},
    'pkill': {'tk': 'tk-end'},
    'pkillman': {'m1': 'm1-end'},
    'pkillpub': {'p1': 'p1-look'},
    'pchannel': {},
    'passist': {'a1': 'a1'},
    'ptrim': {'q1': 'q1', 'q2': 'q2'},
    'ptrimnw': {'q1': 'q1'},
    'ptrimkd': {'q2': 'q2'},
    'plist': {'l2': 'l2'},
    'plistnc': {'l2': 'l2'},
    'pback': {'q1': 'q1'},
    'pbacknc': {'q1': 'q1'},
    'pretire': {'e2': 'e2'},                  # e1 is retired, and e2 kept
    'pkillret': {},
}
# Names that must have no ref and no row: an expired publish, one never
# asked validly, one withdrawn before a kill and past whose G the pool's
# cuts went, one retired, one asked to be retired and never published,
# one asked to be retired while its publish pended and then withdrawn.
ABSENT = {'pplain': ('t5', 't3'), 'prewindf': ('f1',), 'prewindc': ('c1',), 'pkill': ('tw',),
          'passist': ('a2',), 'plist': ('l1',), 'plistnc': ('l1',), 'pback': ('w1',), 'pbacknc': ('w1',),
          'pretire': ('e1', 'e9', 'e3'), 'pkillret': ('k1',)}
# The names published -> the label of a `look` at them, whose `snap`
# answer must name the row node B read (pin_T_look).
LOOKS = {'pplain': {'t1': 't1-look'}, 'pkillpub': {'p1': 'p1-look'}}
# Between a kill and the next instance's answer (T-between.txt): whether
# snap/T is there. manifest:1 kills before the transaction (a crash
# there leaves no snap/T: the design's atomic visibility, the server's);
# publish:1 after it landed (the hook's premise).
BETWEEN = {'pkillman': ('m1', False), 'pkillpub': ('p1', True)}
# The channel's counts in the status of the daemon that answered them
# (pchannel), exactly: four requests answered (version, malformed, name,
# cuts; the peer's is refused before it is read and is not one of them),
# two of them malformed (another greeting is counted as one; a bad name
# is not), one peer, and one request dropped for a client that hung up
# before it was read (#187; the connection that held the channel with a
# greeting that never ended is counted in nothing).
COUNTS = {'pchannel': {'control_answered': 4, 'control_peer': 1, 'control_malformed': 2, 'control_hung_up': 1}}
# pkill's status after tw's withdrawal and the commit past its G, before
# tk is asked (DIR/tw-status.txt), exactly.
TW_STATUS = {'publish_withdrawn': 1, 'publish_pending': 0, 'publish_published': 0}
# The name the hook killed the daemon on, by course, and the hook's
# words in the killed instance's serve.log.
KILLED = {'pkillman': 'm1', 'pkillpub': 'p1', 'pkillret': 'k1'}
KILLED_BY = {'pkillman': 'after the framed manifest PUT 1 landed',
             'pkillpub': 'after the transaction of publish 1 (p1) landed',
             'pkillret': 'after the transaction of retire 1 (k1) landed'}
# The request log's `retire` lines, by instance in order: (T, the answer
# as record.rs words it, the label whose done names the commit asked,
# the label whose done names the commit a `refused other` found, or
# None). A retire's line is written once the uploader has answered, so
# the instance killed after its transaction landed has none (pkillret).
# Since M2.7b-2 (#179) the line ends ` commit=H`, and ` found=H2` after
# `refused other`, and every line must (judge_retire_lines): a daemon from
# before M2.7b-2 writes neither and fails pin_retire_lines.
RETIRES = {'pretire': [[('e1', 'refused other', 'e2', 'e1'), ('e1', 'retired', 'e1', None),
                         ('e1', 'gone', 'e1', None), ('e9', 'gone', 'e1', None),
                         ('e3', 'refused asked', 'e1', None)]],
           'pkillret': [[], [('k1', 'gone', 'k1', None)]]}

# The trim courses (M4.T0; docs/skyzfs-m4-discard-plan.md, "A rewind
# makes the next cut whole", and its item 4 under Rigs): each phase ->
# the name published after its rewind. Phase a commits the trim's holes
# before the rewind; phase b holds the trim's discards through it, with
# object storage down.
TRIM_PHASES = {'ptrim': {'a': 'q1', 'b': 'q2'}, 'ptrimnw': {'a': 'q1'}, 'ptrimkd': {'b': 'q2'},
               'pback': {'a': 'q1'}, 'pbacknc': {'a': 'q1'}}
# The controls, each a plant of `serve --plant` on its own setup and
# serve: course -> the plant, and for each of the three trim lines
# whether the plant must fail it (CAUGHT) or leave it as on the daemon as
# built (SAME). A line that differs from this, either way, fails the run.
TRIM_CONTROLS = {
    # The discards cleared and nothing marked whole: the cuts after the
    # rewind are deltas over the chain that holds the trim's holes, and
    # no whole cut follows.
    'ptrimnw': ('rewind-not-whole', {'nodeb': 'CAUGHT', 'trimmed': 'CAUGHT', 'whole': 'CAUGHT'}),
    # The held cuts abandoned and the whole mark made, the discards kept:
    # the whole cut holds the trim's blocks as holes.
    'ptrimkd': ('rewind-keeps-d', {'nodeb': 'CAUGHT', 'trimmed': 'CAUGHT', 'whole': 'SAME'}),
    # The check of the imports off: the return after the trim is a rewind
    # by the groups' numbers too (more than one group came between), so
    # the content is as on the daemon as built. BACKS judges what is not.
    'pbacknc': ('no-import-check', {'nodeb': 'SAME', 'trimmed': 'SAME', 'whole': 'SAME'}),
}
# The courses that go back by one group: the publish that waits across
# the import. BACK_PLANT is the plant of the two that are controls.
BACKS = {'plist': 'l1', 'plistnc': 'l1', 'pback': 'w1', 'pbacknc': 'w1'}
BACK_CONTROLS = ('plistnc', 'pbacknc')
BACK_PLANT = 'no-import-check'
BACK_KEY = 'cut_back_older'
# Where node B must catch a trim control: blocks of the pool read as
# zeros, as nodeb_check's control `hole`.
TRIM_CAUGHT_AT = ('import', 'mount', 'files', 'copies')
# serve.log's line for each plant (bins/skyzfsd/src/serve.rs).
PLANTED = re.compile(r'^skyzfsd: test hook --plant (\S+): planted, the store breaks this rule on purpose$', re.M)
ZERO_BLOCK = hashlib.sha256(bytes(4096)).digest()[:8].hex()


def flat(text):
    return ' '.join(str(text).split())


def retire_line(result):
    """A `retire` line's result column -> (T, the answer, {key: value}
    of its trailing `key=value` words): `T retired|gone|refused CODE`
    (record.rs, M2.7b-1), and since M2.7b-2 with ` commit=H`, and
    ` found=H2` after `refused other`. The answer is the words before
    the first `commit=`; every word after it must be one `key=value`,
    else the fields are {'?': the line}, which no want matches."""
    t, _, rest = result.partition(' ')
    words = rest.split(' ') if rest else []
    k = next((i for i, w in enumerate(words) if w.startswith('commit=')), len(words))
    fields = {}
    for w in words[k:]:
        key, eq, value = w.partition('=')
        if not eq or key in fields:
            return t, ' '.join(words[:k]), {'?': result}
        fields[key] = value
    return t, ' '.join(words[:k]), fields


def retire_lines(instances):
    """The request log's `retire` lines -> per instance in order, [(T,
    the answer, fields)] (retire_line)."""
    return [[retire_line(ln['result']) for ln in inst['lines'] if ln['event'] == 'publish' and ln['op'] == 'retire']
            for inst in instances]


def judge_retire_lines(seen, want, ends):
    """-> what differs between the retire lines seen and WANT, both per
    instance: T and the answer, in order; and exactly `commit=` the
    commit asked and, only after `refused other`, `found=` the commit
    snap/T named (M2.7b-2). A line with no `commit=` is wrong."""
    if len(seen) != len(want):
        return [f'{len(seen)} instances in the request log, not {len(want)}']
    bad = [f'instance {k + 1}: {", ".join(f"{t} {a}" for t, a, _ in s) or "none"}, not '
           f'{", ".join(f"{t} {a}" for t, a, _, _ in w) or "none"}'
           for k, (s, w) in enumerate(zip(seen, want)) if [x[:2] for x in s] != [x[:2] for x in w]]
    if bad:
        return bad
    for inst, wants in zip(seen, want):
        for (t, a, f), (_, _, asked, found) in zip(inst, wants):
            if not f:
                bad.append(f'{t} {a}: names no commit (a daemon from before M2.7b-2)')
                continue
            need = {'commit': done_commit(ends.get(asked, ''))}
            if found is not None:
                need['found'] = done_commit(ends.get(found, ''))
            if None in need.values() or f != need:
                bad.append(f'{t} {a}: {" ".join(f"{k}={v[:12]}" for k, v in f.items())}, not '
                           f'{" ".join(f"{k}={str(v)[:12]}" for k, v in need.items())}')
    return bad


def judge_progress(ends, want):
    """WANT {label of a progress: label of the publish it asks after}
    -> what differs: each progress must be `done` on the commit its
    publish was done on."""
    bad = []
    for label, flow in want.items():
        got, done = done_commit(ends.get(label, '')), done_commit(ends.get(flow, ''))
        if done is None or got != done:
            bad.append(f'{label} answered {ends.get(label, "nothing")[:60]!r}, {flow} was done on {str(done)[:12]}')
    return bad


def judge_listed(text, absent, there):
    """skyzfs-nodeb refs' lines (NAME, COMMIT, GENERATION) -> what is
    wrong: a name of ABSENT listed, or a name of THERE not listed on its
    commit (None: on any)."""
    refs = {}
    for ln in text.splitlines():
        f = ln.split('\t')
        if len(f) != 3 or not publish_agent.is_hex(f[1], 64) or not publish_agent.is_number(f[2]):
            raise RigError(f'skyzfs-nodeb refs: not a name, a commit and a generation: {ln!r}')
        refs[f[0]] = f[1]
    bad = [f'{n} is listed (on {refs[n][:12]})' for n in absent if n in refs]
    for n, c in there.items():
        if n not in refs:
            bad.append(f'{n} is not listed')
        elif c is not None and refs[n] != c:
            bad.append(f'{n} is listed on {refs[n][:12]}, not {c[:12]}')
    return bad


def read_ends(text):
    """ends.tsv -> {label: answer}; a label twice is the rig's error."""
    out = {}
    for ln in text.splitlines():
        if not ln:
            continue
        f = ln.split('\t', 1)
        if len(f) != 2 or not f[0]:
            raise RigError(f'ends.tsv: not LABEL and an answer: {ln!r}')
        if f[0] in out:
            raise RigError(f'ends.tsv: label {f[0]} twice')
        out[f[0]] = f[1]
    return out


def judge_ends(course, ends):
    """-> [(label, ok, answer, allowed)]; a label missing is the rig's error."""
    want = EXPECTED[course]
    missing = [k for k in want if k not in ends]
    if missing:
        raise RigError(f'the course left no answer for {", ".join(missing)}')
    extra = [k for k in ends if k not in want]
    if extra:
        raise RigError(f'answers the table does not know: {", ".join(extra)}')
    return [(k, any(ends[k].startswith(a) for a in want[k]), ends[k], want[k]) for k in want]


def read_published(text, first=False):
    """published.tsv -> {T: the last request asked of it}, or the first
    with `first`."""
    out = {}
    for ln in text.splitlines():
        if not ln:
            continue
        f = ln.split('\t')
        if len(f) != 7 or not (f[1].isdigit() and f[4].isdigit() and f[6].isdigit()) \
                or len(f[2]) != 32 or len(f[3]) != 32:
            raise RigError(f'published.tsv: not T, G, A, S, C, a path and a createtxg: {ln!r}')
        if first and f[0] in out:
            continue
        out[f[0]] = {'name': f[0], 'group': int(f[1]), 'attachment': f[2], 'state': f[3], 'after': int(f[4]),
                     'manifest': f[5], 'txg': int(f[6])}
    return out


def read_snap_row(text):
    """skyzfs-nodeb snap-row's lines -> {'ref': (commit, gen) or None,
    'row': dict, None (no row) or 'unreadable', 'manifest': (len, hash,
    matches) or None (no object) or absent}."""
    got = {}
    for ln in text.splitlines():
        f = ln.split('\t')
        if f[0] == 'ref':
            got['ref'] = None if f[1:] == ['none'] else (f[1], f[2]) if len(f) == 3 else RigError
        elif f[0] == 'snaprow':
            if f[1:] == ['none']:
                got['row'] = None
            elif f[1] == 'unreadable':
                got['row'] = 'unreadable'
            elif len(f) == 8 and f[2].isdigit() and f[3].isdigit() and f[6].isdigit():
                got['row'] = {'state': f[1], 'number': int(f[2]), 'group': int(f[3]), 'commit': f[4],
                              'snap': f[5], 'manifest_len': int(f[6]), 'manifest_hash': f[7]}
            else:
                got['row'] = RigError
        elif f[0] == 'manifest':
            got['manifest'] = None if f[1:] == ['none'] else (int(f[1]), f[2], f[3] == 'matches') \
                if len(f) == 4 and f[1].isdigit() and f[3] in ('matches', 'differs') else RigError
    if RigError in got.values() or 'ref' not in got or 'row' not in got:
        raise RigError(f'skyzfs-nodeb snap-row said what the rig cannot read: {flat(text)[:300]}')
    return got


def done_commit(answer):
    """`done commit=H`, or `look`'s `snap commit=H ...` -> H; anything
    else -> None."""
    f = answer.split()
    if ((len(f) == 2 and f[0] == 'done') or (len(f) == 7 and f[0] == 'snap')) and f[1].startswith('commit='):
        return f[1][len('commit='):]
    return None


def judge_look(answer, row):
    """`look`'s `snap commit=H state=S number=N group=G manifest-len=L
    manifest-hash=X` against the row node B read -> [what differs]
    (#140's review, N6): its commit, state, cut, group and manifest."""
    f = dict(w.split('=', 1) for w in answer.split()[1:] if '=' in w)
    if not isinstance(row, dict):
        return ['node B read no row to compare the look with']
    want = {'commit': row['commit'], 'state': row['state'], 'number': str(row['number']), 'group': str(row['group']),
            'manifest-len': str(row['manifest_len']), 'manifest-hash': row['manifest_hash']}
    return [f'the look says {k} {f.get(k, "nothing")}, the row {v}' for k, v in want.items() if f.get(k) != v]


def other_commit(commit):
    """ctl_commit's commit: COMMIT with its first digit changed, so
    that the line's short ids (12 digits) differ as the commits do."""
    return ('0' if commit[0] != '0' else '1') + commit[1:]


def judge_row(got, req, commit):
    """What node B found of snap/T against the request asked and the
    commit `done` named -> [what is wrong] (empty when it holds)."""
    bad = []
    ref, row = got.get('ref'), got.get('row')
    if ref is None:
        bad.append('no ref snap/T')
    elif ref[0] != commit:
        bad.append(f'the ref is on {ref[0][:12]}, done named {str(commit)[:12]}')
    if row is None:
        bad.append('no row skyzfs/snap/T')
        return bad
    if row == 'unreadable':
        bad.append('a row that is not of version 1')
        return bad
    if ref is not None and row['commit'] != ref[0]:
        bad.append(f"the row names commit {row['commit'][:12]}, the ref {ref[0][:12]}")
    if row['state'] != req['state']:
        bad.append(f"the row's cut state {row['state']} is not the one asked, {req['state']}")
    if row['number'] <= req['after']:
        bad.append(f"the row's cut {row['number']} was not counted after C = {req['after']}")
    if row['group'] < req['group']:
        bad.append(f"the row's cut is of group {row['group']}, below G = {req['group']}")
    return bad


def judge_manifest(got, sent):
    """-> [what is wrong] with the ZFS manifest node B fetched (bytes in
    `fetched`, None where not fetched) against the agent's `sent`."""
    m = got.get('manifest', 'absent')
    if m == 'absent':
        return ['node B did not fetch the manifest']
    if m is None:
        return ['no manifest object where the row says']
    bad = []
    if not m[2]:
        bad.append(f'the manifest object ({m[0]} bytes) is not the length and hash the row names')
    if got.get('fetched') is not None and got['fetched'] != sent:
        bad.append(f"the manifest object is not the bytes the agent sent ({len(got['fetched'])} and {len(sent)})")
    return bad


def cut_lines(instances):
    """The request log's `cut` lines -> [(number, group, itself, pid, line)]."""
    out = []
    for inst in instances:
        for ln in inst['lines']:
            if ln['event'] == 'cut':
                if not (ln['result'].isdigit() and ln['sectors'].isdigit() and ln['sector'] in ('itself', 'rewind')):
                    raise RigError(f"request log line {ln['line']}: a cut line that does not read")
                out.append((int(ln['sectors']), int(ln['result']), ln['sector'] == 'itself', inst['pid'], ln['line']))
    return out


def rewind_committed(cuts, cut, req, named):
    """prewind's premise (B2): CUT, the (state, number, group) node B's
    row named once the store was back, must be of the state asked,
    counted after C, of group G or later, and one whose `cut` line says
    it opens only as a rewind; NAMED, the number of the cut that made
    r1, must not be an earlier one that opens as itself (then CUT was
    never offered to the publish). r1 made by CUT, or by an earlier cut
    that opens only as a rewind, is no premise's failure: it is the fault
    the course is there to catch, and the row's pin (judge_cut) says so
    as a verdict, which a premise after it must not turn into the rig's
    error (#139's second look, D1) -> [what does not hold]."""
    if cut is None:
        return ['node B\'s row named no cut after the store came back']
    state, number, group = cut
    bad = []
    if state != req['state']:
        bad.append(f'the row\'s cut is of state {state}, not the one asked')
    if number <= req['after']:
        bad.append(f"the row's cut {number} is not counted after C = {req['after']}")
    if group < req['group']:
        bad.append(f"the row's cut is of group {group}, below G = {req['group']}")
    same = [c for c in cuts if c[0] == number and c[1] == group]
    if not same:
        bad.append(f'no cut line of number {number} and group {group} in the request log')
    elif any(c[2] for c in same):
        bad.append(f'cut {number} (group {group}) opens as itself: no daemon would pass it over')
    if named is not None and named < number and any(c[0] == named and c[2] for c in cuts):
        bad.append(f'r1 was made by cut {named}, which opens as itself, before cut {number} was committed')
    return bad


def withdrawn_past(instances, name, group):
    """pkill's premise (B3): the instance that answered NAME's withdrawal,
    whatever it answered (#141's review, B2: whether it was `withdrawn`
    is pin_answer_tw-withdraw's and the status pin's), and the cuts it
    counted after that line, of group GROUP or later, that open as
    itself -> (pid or None, [(number, group)])."""
    for inst in instances:
        for ln in inst['lines']:
            if ln['event'] == 'publish' and ln['op'] == 'withdraw' and ln['result'].split(' ', 1)[0] == name:
                return inst['pid'], [(int(c['sectors']), int(c['result'])) for c in inst['lines']
                                     if c['event'] == 'cut' and c['line'] > ln['line'] and c['sector'] == 'itself'
                                     and c['result'].isdigit() and int(c['result']) >= group]
    return None, []


def rewind_cuts(instances, after, stop=None):
    """The ground of rule (R) in the request log's cut lines alone: the
    cuts counted after AFTER whose group is not above the highest group
    of that instance's cut lines before them, up to the first line for
    which STOP holds (all of them where STOP is None) -> (whether a
    STOP line was found, [(number, group, the highest before, its ns)]).
    No premise reads the daemon's answer to the request it judges
    (#141's review, B2): a daemon that does not refuse or end a request
    fails a pin (exit 1), and the rig's error stays the rig's."""
    for inst in instances:
        top, seen = None, []
        for ln in inst['lines']:
            if stop is not None and stop(ln):
                return True, seen
            if ln['event'] == 'cut' and ln['result'].isdigit() and ln['sectors'].isdigit():
                number, group = int(ln['sectors']), int(ln['result'])
                if top is not None and number > after and group <= top:
                    seen.append((number, group, top, ln['ns']))
                top = group if top is None else max(top, group)
        if stop is None and seen:
            return False, seen
    return False, []


def asked_line(name, after):
    """-> a STOP for rewind_cuts: the request log's line of NAME's ask
    with C = AFTER, whatever the daemon answered. skyzfsd writes C in
    the line's sectors column (record.rs). The ask's own line, so that a
    later ask of NAME cannot stand in for it when its line is missing
    (review of #141, N3)."""
    return lambda ln: (ln['event'] == 'publish' and ln['op'] == 'asked' and ln['result'].split(' ', 1)[0] == name
                       and ln['sectors'] == str(after))


def withdraw_line(name):
    """-> a STOP for rewind_cuts: the request log's line of NAME's
    withdrawal, whatever the daemon answered."""
    return lambda ln: (ln['event'] == 'publish' and ln['op'] == 'withdraw'
                       and ln['result'].split(' ', 1)[0] == name)


def cuts_since(instances, after, since, stop):
    """The cuts counted after AFTER whose lines come after the monotonic
    ns SINCE, in the instance where STOP holds, up to that line ->
    [(number, group)]; [] where no line is STOP."""
    for inst in instances:
        seen = []
        for ln in inst['lines']:
            if stop(ln):
                return seen
            if (ln['event'] == 'cut' and ln['sectors'].isdigit() and ln['result'].isdigit()
                    and int(ln['sectors']) > after and ln['ns'] > since):
                seen.append((int(ln['sectors']), int(ln['result'])))
    return []


def ask_deadline(agent_text, name):
    """agent.tsv -> the monotonic ns by which NAME's first publish has
    expired at the latest counted from the agent's send: its start plus
    its `--expiry-s` (600 where none was given; the daemon counts from
    its acceptance, which is later, so a cut before this is within the
    expiry). None where the agent asked no publish of NAME."""
    for ln in agent_text.splitlines():
        f = ln.split('\t')
        if len(f) < 3 or not f[0].isdigit():
            continue
        words = f[2].split()
        if words[:3] != ['publish', '--name', name]:
            continue
        expiry = words[words.index('--expiry-s') + 1] if '--expiry-s' in words[:-1] else '600'
        if not expiry.isdigit():
            raise RigError(f'agent.tsv: an expiry that is not a number: {ln[:200]!r}')
        return int(f[0]) + int(expiry) * 1_000_000_000
    return None


def judge_ended(instances, name, ns):
    """-> [what is wrong]: NAME's first end in the request log (a
    `publish ended` line) must be `refused rewound`, after NS (the
    ground's cut; prewindf's pin of rule (R) ending a waiting publish)."""
    ended = [ln for inst in instances for ln in inst['lines']
             if ln['event'] == 'publish' and ln['op'] == 'ended' and ln['result'].split(' ', 1)[0] == name]
    if not ended:
        return [f'the request log never ends {name}']
    first, bad = ended[0], []
    if first['result'] != f'{name} refused rewound':
        bad.append(f"{name}'s first end is {first['result']!r} (line {first['line']})")
    if first['ns'] <= ns:
        bad.append(f"{name}'s first end (line {first['line']}) came before the rewind cut")
    return bad


def exact_counts(status, want):
    """-> [what differs]: each key of WANT in STATUS, exactly."""
    return [f'{k} is {status.get(k) or "missing"}, not {v}' for k, v in want.items() if status.get(k) != str(v)]


def judge_cut(cuts, row):
    """-> [what is wrong]: the row's cut must be a cut the daemon counted,
    of that group, and one that opens as itself."""
    same = [c for c in cuts if c[0] == row['number']]
    if not same:
        return [f"no cut line of number {row['number']} in the request log"]
    if not any(c[1] == row['group'] for c in same):
        return [f"cut {row['number']} is of group {', '.join(str(c[1]) for c in same)} in the request log, "
                f"the row says {row['group']}"]
    if not any(c[1] == row['group'] and c[2] for c in same):
        return [f"cut {row['number']} (group {row['group']}) opens only with a rewind"]
    return []


def counted_between(cuts, after, lo, hi):
    """Cuts counted after C whose group is in [lo, hi): what a publish
    of G = hi must pass over (pplain's t4)."""
    return [c for c in cuts if c[0] > after and lo <= c[1] < hi]


def read_assists(text):
    """assist.tsv (publish_agent.py --assist) -> [{'name', 't0', 't1',
    'value', 'before', 'mid', 'after'}]; a line that does not read is the
    rig's error."""
    keys = ('t0', 't1', 'value', 'before', 'mid', 'after')
    out = []
    for k, ln in enumerate(text.splitlines()):
        f = ln.split('\t')
        if len(f) != 7 or not f[0] or not all(x.isdigit() for x in f[1:]):
            raise RigError(f'assist.tsv line {k + 1}: not `T ns ns value before mid after`: {ln[:200]!r}')
        out.append(dict(zip(keys, map(int, f[1:])), name=f[0]))
    return out


def cut_times(instances):
    """The request log's `cut` lines -> [(ns, number, group)]."""
    return [(ln['ns'], int(ln['sectors']), int(ln['result'])) for inst in instances for ln in inst['lines']
            if ln['event'] == 'cut' and ln['sectors'].isdigit() and ln['result'].isdigit()]


def requests_span(agent_text, name):
    """agent.tsv -> the seconds from the first request about NAME to the
    last answer about it, or None where there was none."""
    spans = []
    for ln in agent_text.splitlines():
        f = ln.split('\t')
        if len(f) >= 3 and f[0].isdigit() and f[1].isdigit() and f[2].split()[1:3] == ['--name', name]:
            spans.append((int(f[0]), int(f[1])))
    if not spans:
        return None
    return (max(t1 for _, t1 in spans) - min(t0 for t0, _ in spans)) / 1e9


def read_marks(text):
    """accepted.tsv (publish_agent.py --assist) -> {T: {'accepted': (ns,
    W, A), 'end': (ns, W, VERB)}}; a line that does not read, or a mark
    twice, is the rig's error."""
    out = {}
    for k, ln in enumerate(text.splitlines()):
        f = ln.split('\t')
        ok = len(f) == 5 and bool(f[0]) and f[1] in ('accepted', 'end') and f[2].isdigit() and f[3].isdigit() \
            and f[1] not in out.get(f[0], {}) and bool(f[4])
        last = f[4] if ok else None
        if ok and f[1] == 'accepted':
            try:
                last = float(f[4])
            except ValueError:
                ok = False
            ok = ok and last > 0
        if not ok:
            raise RigError(f'accepted.tsv line {k + 1}: not `T accepted|end ns group A|verb`, or a mark twice: '
                           f'{ln[:200]!r}')
        out.setdefault(f[0], {})[f[1]] = (int(f[2]), int(f[3]), last)
    return out


def a1_premise(g, marks, rows, txgs):
    """premise_a1_needed_the_assist from the kstat and the agent's own
    records alone (#145's F1): G, a1's marks, its assists and the txgs
    kstat -> (holds, detail)."""
    if 'end' not in marks:
        return False, 'a1 was accepted and has no end mark'
    w_acc, w_end, verb = marks['accepted'][1], marks['end'][1], marks['end'][2]
    top = max([w_end] + [r['after'] for r in rows])
    said = (f'a1 asked with G {g}: the newest group that wrote was {w_acc} when it was accepted and {top} by its '
            f'end ({verb}), over {len(rows)} assists')
    if w_acc >= g:
        return False, said + ': G was written before any assist'
    if top < g:
        if verb == 'pending':
            return False, said + ': the assists never took the pool to G, so nothing could carry a1'
        return True, said + ': below G at the end, so the end was the daemon\'s alone (the pins judge it)'
    crossed = [k + 1 for k, r in enumerate(rows) if r['before'] < g <= r['after']]
    theirs = {x for r in rows for x in range(r['before'] + 1, r['after'] + 1)}
    # Below G a group carries nothing: the hold's history may write one.
    stray = sorted(x for x in written_groups(txgs, w_acc, top) - theirs if x >= g)
    if not crossed:
        return False, said + ': no assist took the pool across G'
    if stray:
        return False, said + f": groups no assist wrote: {', '.join(map(str, stray[:10]))}"
    return True, said + f': assist {crossed[0]} took it across G, and every group from G on that wrote was an assist\'s'


def pace_faults(rows, accepted_ns, after, end=None, name=None):
    """A publish's assists against the decided pace -> (faults, slow).
    AFTER is the agent's wait A in s, END its end mark (ns, group, verb),
    NAME the publish's name (#145's third look, N1: a publish with no
    assist has no row to take it from).

    The faults are floors, the premise's verdict (#145's G2, and the
    lead's answer to the next look's S1): the first assist at least A
    after the acceptance; each of the next ASSIST_BURST - 1 at least the
    agent's pause after the end of the one before (its loop's sleep(1)
    after the sync, as #144's engine pauses after `assisted_ms`: 1 s at
    the decided A of ASSIST_AFTER s or more, since neither agent's pause
    grows with A, and scaled down with a shorter A so a test's clock
    scales too: #145's third look, S5); the rest at least 0.95 A after
    the one before, start to start (the agent measures its wait from a
    kstat read, not from the set).

    The slow ones are each gap more than 3 times its decided value
    (the first over 3 A after the acceptance; a pause in the burst over
    3 pauses; a gap past it over 3 A; a publish that ended `pending`
    over 3 A after its last assist's end, or its acceptance with none).
    They are only an observation, obs_assist_gap_over_3x: a slow runner
    must not make a verdict flaky. Their seconds have two decimals, so
    that a gap just over 3 times its value does not print as 3 times it
    (N1)."""
    bad, slow = [], []
    a = after * 1e9
    pause = min(1e9, a / publish_agent.ASSIST_AFTER)
    name = name or (rows[0]['name'] if rows else 'the publish')
    if rows:
        first = rows[0]['t0'] - accepted_ns
        if first < a:
            bad.append(f"{name}'s first assist {first / 1e9:.1f} s after its acceptance, before {after} s")
        if first > 3 * a:
            slow.append(f"{name}'s first assist {first / 1e9:.2f} s after its acceptance")
    for k in range(1, len(rows)):
        if k < publish_agent.ASSIST_BURST:
            gap = rows[k]['t0'] - rows[k - 1]['t1']
            if gap < pause:
                bad.append(f"{name}'s assist {k + 1} {gap / 1e9:.2f} s after the end of the one before, "
                           f'in the burst, before the pause of {pause / 1e9:g} s')
            if gap > 3 * pause:
                slow.append(f"{name}'s assist {k + 1} {gap / 1e9:.2f} s after the end of the one before, in the burst")
            continue
        gap = rows[k]['t0'] - rows[k - 1]['t0']
        if gap < 0.95 * a:
            bad.append(f"{name}'s assist {k + 1} {gap / 1e9:.1f} s after the one before, past the burst")
        if gap > 3 * a:
            slow.append(f"{name}'s assist {k + 1} {gap / 1e9:.2f} s after the one before")
    if end is not None and end[2] == 'pending':
        last = rows[-1]['t1'] if rows else accepted_ns
        if end[0] - last > 3 * a:
            since = 'its last assist' if rows else 'its acceptance, with no assist'
            slow.append(f'{name} ended pending {(end[0] - last) / 1e9:.2f} s after {since}')
    return bad, slow


def assists_paced(rows, marks, names=('a1', 'a2')):
    """Each accepted publish of NAMES against the decided pace (MARKS as
    read_marks gives them) -> ([(name, faults)], slow): the faults per
    publish, and every publish's slow gaps together, a1's and a2's
    alike (#145's third look, T5: a1's were once replaced by a2's)."""
    faults, slow = [], []
    for t in names:
        if 'accepted' in marks.get(t, {}):
            early, late = pace_faults([r for r in rows if r['name'] == t], marks[t]['accepted'][0],
                                      marks[t]['accepted'][2], marks[t].get('end'), t)
            faults.append((t, early))
            slow += late
    return faults, slow


def written_groups(text, lo, hi):
    """The txgs kstat -> the groups committed after LO up to HI that wrote
    (`nwritten` above 0). The kstat must list every group in that range:
    one that has dropped out of its history is the rig's error."""
    seen = {}
    for ln in text.splitlines()[1:]:
        f = ln.split()
        if len(f) >= 6 and f[0].isdigit() and f[2] == 'C':
            if not f[5].isdigit():
                raise RigError(f'the txgs kstat: nwritten is not a number: {ln[:200]!r}')
            seen[int(f[0])] = int(f[5]) > 0
    missing = [g for g in range(lo + 1, hi + 1) if g not in seen]
    if missing:
        raise RigError(f'the txgs kstat lacks {len(missing)} of the groups {lo + 1} to {hi} '
                       f'(first {missing[0]})')
    return {g for g in range(lo + 1, hi + 1) if seen[g]}


def kstat_groups(text, lo, hi):
    """The txgs kstat -> (groups that wrote, groups that wrote nothing)
    committed after LO up to HI (written_groups' range)."""
    wrote = len(written_groups(text, lo, hi))
    return wrote, hi - lo - wrote


def assist_pace(rows, cuts, before, after, flow_s, txgs):
    """A publish's assists (ROWS, at least two), the log's cut times, the
    statuses around its publish, that publish's span in seconds and the
    txgs kstat after it -> the pace's figures."""
    span = (rows[-1]['t1'] - rows[0]['t0']) / 1e9
    if span <= 0 or not flow_s:
        raise RigError(f'assists over {span} s in a publish of {flow_s} s: no pace to read')

    lacks = sorted({f'{k} ({w})' for w, st in (('before', before), ('after', after))
                    for k in ('uploaded', 'upload_blocks') if not st.get(k, '').isdigit()})

    def diff(key):
        # A status without the count is the daemon's, not the rig's: the
        # line says so and gives no upload figures (#145's F2).
        return None if lacks else int(after[key]) - int(before[key])
    per = lambda n, s: None if n is None else round(n * 60 / s, 1)  # noqa: E731
    groups, empty = kstat_groups(txgs, rows[0]['before'], rows[-1]['after'])
    counted = len([c for c in cuts if rows[0]['t0'] <= c[0] <= rows[-1]['t1']])
    uploaded = diff('uploaded')
    blocks = diff('upload_blocks')
    return {
        'lacks': lacks,
        'assists': len(rows), 'seconds': round(span, 1), 'assists_per_min': per(len(rows), span),
        'groups': groups, 'groups_per_min': per(groups, span), 'empty': empty,
        'cuts': counted, 'cuts_per_min': per(counted, span),
        'set_wrote': len([r for r in rows if r['mid'] > r['before']]),
        'sync_wrote': len([r for r in rows if r['after'] > r['mid']]),
        'flow_s': round(flow_s, 1), 'uploaded': uploaded, 'uploads_per_min': per(uploaded, flow_s),
        'blocks': blocks, 'blocks_per_min': per(blocks, flow_s),
    }


def trim_case(records, dcuts, phase, number):
    """A trim course's phase, from the request log's records and cuts
    (cut_daemon_check.records_of, with the rig's marks) -> (blocks,
    trims, cut).

    blocks: {block: hash} of the blocks written while PHASE's files were
    (between the marks PHASE-begin and PHASE-end; the hash, the first 8
    bytes of SHA-256, as the last `applied` write there left the block),
    discarded whole after PHASE-end and before PHASE-rewind, and neither
    written nor discarded again from PHASE-end, those discards apart, up
    to the instant of cut NUMBER: the first cut of that number counted
    after PHASE-rewind. A block no write there covered whole, a block of
    zeros, and a write-zeroes are left out: zeros read alike as a hole.
    These are what the rewound pool may need and the trim discarded:
    the cut after the rewind must carry them as written (design §4.1: a
    discard changes nothing in the store; M4.2's whole cut).
    trims: {block: the index of its first discard after PHASE-end}: a
    hole a cut after it took stays in the chain whatever discards the
    block again (autotrim can discard a block twice).
    cut: that cut (a record of records_of's cuts), or None where no cut
    of that number was counted after the rewind; the blocks are then
    read to the log's end."""
    at = {}
    for r in records:
        if 'mark' in r['flags']:
            at.setdefault(r['mark'], r['i'])
    names = [f'{phase}-begin', f'{phase}-end', f'{phase}-rewind']
    lack = [n for n in names if n not in at]
    if lack:
        raise RigError(f"no mark {', '.join(lack)} in marks.tsv")
    begin, end, rewind = (at[n] for n in names)
    if not begin < end < rewind:
        raise RigError(f'the marks {", ".join(names)} are not in that order in the request log')
    cut = next((c for c in dcuts if c['number'] == str(number) and c['prefix'] > rewind), None)
    stop = cut['prefix'] if cut is not None else len(records) - 1
    written, trims, later = {}, {}, set()
    for r in records[begin:stop + 1]:
        f = r['flags']
        if (f and f not in (['discard'], ['trim'])) or not r['bytes']:
            continue            # marks, receipts, barriers, an instance
        lo, hi = r['offset'] // cut_daemon_check.BLOCK, (r['offset'] + r['bytes'] - 1) // cut_daemon_check.BLOCK
        if f == ['trim']:
            whole, part = cut_daemon_check.full_blocks(r['offset'], r['bytes'])
            if end <= r['i'] < rewind:
                for k in whole:
                    trims.setdefault(k, r['i'])
            elif r['i'] > rewind:
                later.update(whole + part)
            continue
        # A write (no flag), or a write-zeroes (`discard`, records_of's).
        if r['i'] < end:
            hs = r.get('hashes') if not f else None
            for k in range(lo, hi + 1):
                written[k] = hs[k - lo] if hs else None
        else:
            later.update(range(lo, hi + 1))
    blocks = {k: h for k, h in written.items() if h and h != ZERO_BLOCK and k in trims and k not in later}
    return blocks, {k: trims[k] for k in blocks}, cut


def image_hashes(path, blocks):
    """{block: hash} of BLOCKS in the image at PATH (a block past its end
    reads as zeros); None where there is no image."""
    if not os.path.exists(path):
        return None
    out = {}
    with open(path, 'rb') as f:
        for k in sorted(blocks):
            f.seek(k * cut_daemon_check.BLOCK)
            b = f.read(cut_daemon_check.BLOCK)
            out[k] = hashlib.sha256(b + bytes(cut_daemon_check.BLOCK - len(b))).digest()[:8].hex()
    return out


def judge_trimmed(want, got, cut):
    """The case's blocks WANT ({block: hash}) against node B's image of
    the snapshot GOT ({block: hash}, or None) -> [what is wrong]: each must
    read as written, in the cut after the rewind (CUT, None where the
    published cut was not counted after it)."""
    if cut is None:
        return ['the published cut was not counted after the rewind']
    if got is None:
        return ['node B fetched no image of the snapshot']
    bad = [k for k in sorted(want) if got.get(k) != want[k]]
    if not bad:
        return []
    zeros = sum(1 for k in bad if got.get(k) == ZERO_BLOCK)
    k = bad[0]
    return [f'{len(bad)} of {len(want)} blocks are not as written ({zeros} of them zeros, a hole); the first, '
            f'block {k} (byte {k * cut_daemon_check.BLOCK}), reads {got.get(k)}, written {want[k]}']


def hole_committed(dcuts, last, rewind_at, row):
    """Phase a's premise: the trim's holes committed before the rewind.
    ROW, the cut (state, number, group) node B's row named before the
    export (a-holed-row.txt), must be at or after the first cut counted
    after LAST, the latest of the case's blocks' first discards (so that
    every block's hole is in a cut committed), and that cut must have
    been counted before the rewind (the record REWIND_AT) -> [what does
    not hold]."""
    first = next((c for c in dcuts if c['prefix'] > last), None)
    if first is None:
        return ['no cut was counted after the trim']
    if first['prefix'] > rewind_at:
        return [f"the first cut after the trim, {first['number']}, was counted after the rewind"]
    if row is None:
        return ["node B's row named no cut before the export"]
    if row[1] < int(first['number']):
        return [f"node B's row named cut {row[1]} before the export, not the trim's cut {first['number']} or a "
                'later one: its holes were not committed before the rewind']
    return []


def stall_held(down, export, rewound, down_at, first):
    """Phase b's premise: the trim's discards never let go before the
    rewind. Nothing was committed from the store's stop (the statuses'
    `uploaded` at the stop DOWN, at the export EXPORT and once the rewound
    pool was at the abandoned top, REWOUND, are one and the same), a cut
    was held at the export, and the case's first discard (the record
    FIRST) came after the stop (the mark b-down, the record DOWN_AT) ->
    [what does not hold]."""
    bad = []
    ups = [s.get('uploaded', '') for s in (down, export, rewound)]
    if not all(u.isdigit() for u in ups) or len(set(ups)) != 1:
        bad.append(f"uploaded at the stop, the export and the abandoned top: {', '.join(u or 'none' for u in ups)}, "
                   'not one and the same')
    held = export.get('cuts_held', '')
    if not (held.isdigit() and int(held) > 0):
        bad.append(f'cuts held at the export: {held or "none"}')
    if down_at is None or first < down_at:
        bad.append('a discard of the case before the store stopped')
    return bad


def before_a_commit(rows, dcuts, state, first):
    """rows.tsv (cut_watch.py: node B's looks at head's row) -> the
    numbers of the cuts of DCUTS counted while no cut of the rewound
    history was committed: before a look at which the row of cut state
    STATE named a cut before number FIRST, the first of that history. A
    line's time is the look's end, so a look counts from the end of the
    one before it: it began after every cut counted until then."""
    until, ended = None, None
    for ln in rows.splitlines():
        f = ln.split('\t')
        if len(f) != 4 or not f[0].isdigit():
            raise RigError(f'rows.tsv: not a time, head, row and lease: {ln!r}')
        row = f[2].split()
        if ended is not None and len(row) == 3 and row[0] == state and row[1].isdigit() and int(row[1]) < first:
            until = ended
        ended = int(f[0])
    return {c['number'] for c in dcuts if until is not None and c['ns'] < until}


def passed_over(dcuts, t, rewind, since, number, uncommitted=frozenset()):
    """The premise that the rewind's own whole cut is the one judged. A
    cut that passes over the number of a group the rewind abandoned may be
    of an import back to that history, so the daemon makes it whole again
    (design §5.2), which mends what the first whole cut left out: a
    planted defect of that one would read SAME, and a real one would pass.
    Whether a cut from the record SINCE up to cut NUMBER passed over a
    group above T that was cut before the rewind (the record REWIND) ->
    [each that did]. SINCE is when a cut could be committed again: while
    none can, the daemon hands what it holds, a planted defect's discards
    too, from each whole cut to the next. In phase b that is the store's
    return (the mark b-up; stall_held shows that none was committed
    before). In phase a the store is up, and it is the import's return (a
    mark session-K-ready): the import's own groups skip some (T+2 and T+4,
    run 51878011270: 11 and 13 over 12), milliseconds apart, before a
    whole cut can be committed. The last of them, T+6, came 24 to 41 ms after
    that mark in run 52088449817. In pback it passes over T+5, which the
    import at N-1 wrote. So phase a also leaves out the cuts UNCOMMITTED
    (before_a_commit): node B's row still named a cut from before the
    rewind once they had been counted. Such a cut hands on a planted
    defect's discards as said, but it is whole by itself: it does mend a
    first cut that was not. The premise's line names it and says so."""
    abandoned = sorted({c['txg'] for c in dcuts if c['prefix'] < rewind and c['txg'] > t})
    bad, newest = [], None
    for c in dcuts:
        if c['prefix'] < rewind:
            continue
        over = [g for g in abandoned if newest is not None and newest < g < c['txg']]
        if over and c['prefix'] > since and c['number'] not in uncommitted:
            bad.append(f"cut {c['number']} of group {c['txg']}, after group {newest}, passed over "
                       f"{', '.join(map(str, over))} of the abandoned history: it is whole again")
        newest = c['txg']
        if c['number'] == str(number):
            break
    return bad


def judge_whole(before, after):
    """`uploaded_whole` in the status before the rewind and once the name
    was published -> [what is wrong]: a whole cut uploaded after the
    rewind (M4.2: the first cut after a rewind is whole, and the cut that
    takes its map is whole too)."""
    b, a = before.get('uploaded_whole', ''), after.get('uploaded_whole', '')
    if not (b.isdigit() and a.isdigit()):
        raise RigError(f'uploaded_whole before the rewind {b or "none"}, after the publish {a or "none"}: '
                       'the statuses cannot say')
    return [] if int(a) > int(b) else [f'uploaded_whole {b} before the rewind and {a} once published: no whole cut '
                                       'uploaded after the rewind']


def nodeb_control(seen):
    """Node B's stages on a trim control -> CAUGHT (at a stage of
    TRIM_CAUGHT_AT), SAME (every stage passed), or CAUGHT_AT_<STAGE>
    (elsewhere: the plant's catch is not the one the line pins)."""
    st = seen.failed()
    if st is None:
        return 'SAME'
    return 'CAUGHT' if st in TRIM_CAUGHT_AT else f'CAUGHT_AT_{st.upper()}'


LABEL_TXG = re.compile(r'^\s*txg = (\d+)\s*$', re.M)


def label_txgs(text):
    """zdb -lu's output -> the group (`txg = N`, dump_uberblock) of each
    uberblock it printed, in its order. zdb prints each valid uberblock
    once, in the first label that holds it; the label's config has
    `txg: N`, which is not an uberblock's."""
    return [int(m) for m in LABEL_TXG.findall(text)]


def landed_at(text, t):
    """zdb -lu's output read after the export and before `import -T T`
    -> what keeps the import from loading T itself, [] when nothing.
    -T loads the best uberblock at or below T that the labels hold
    (vdev_uberblock_load_done skips ub_txg > spa_load_max_txg) and says
    so only in the debug log: with T's slot (T mod 32 at ashift 12)
    overwritten by a later group, the pool imported is an older one."""
    if not text.strip():
        return ['zdb -lu read nothing before the import']
    txgs = label_txgs(text)
    if not txgs:
        return [f'no uberblock in the labels before the import: {text.strip().splitlines()[-1]}']
    if t not in txgs:
        return [f'no uberblock of group {t} among the {len(txgs)} in the labels before the import (groups '
                f'{min(txgs)} to {max(txgs)}): -T {t} loads the best one below it']
    return []


def trim_lines(name, trim, seen_of, records, dcuts, text_of, put, holds, premise):
    """The trim courses' lines (M4.T0), through main's PUT, HOLDS and
    PREMISE -> the exit their controls ask for (0, or 1 where a control
    line differs from TRIM_CONTROLS). SEEN_OF: T -> (phase, node B's
    Seen, the case's blocks, their discards, the cut after the rewind,
    node B's image's hashes of the blocks, the row), for each T node B
    read.

    For each phase, on the daemon as built (pins), or as its plant's
    control (`ctl_PLANT_*`, CAUGHT or SAME as TRIM_CONTROLS says):
    - nodeb: node B's stages on snap/T, zdb first (every copy of every
      block the pool reaches), then the import, the snapshot and its
      files against the agent's manifest;
    - trimmed: the case's blocks read in node B's image as written: the
      cut after the rewind carries the trimmed blocks the rewound pool
      may need (design §4.1, a discard changes no content in the store;
      M4.2);
    - whole: a whole cut uploaded after the rewind (`uploaded_whole`).
    And, pins on both: snap/T's cut is of a group above the abandoned
    history's top (pin_T_above_top; with pin_T_row and pin_T_cut,
    nothing of the abandoned history is published).
    The premises: the plant serve.log names (none on ptrim); `-T` loaded
    T itself (imported_at_t: T's uberblock in zdb -lu's labels after the
    export, PHASE-labels.txt; else a control would differ on an older
    pool, exit 1 for the rig's fault); no cut passed over an abandoned
    group once one could be committed after the rewind (passed_over); the
    case's blocks are there; phase a committed their holes before the rewind
    (hole_committed), phase b held their discards through it (stall_held).
    Lines first, then the premises, so that a premise that fails leaves
    the lines in the table."""
    rc = 0
    plant, want = TRIM_CONTROLS.get(name, (None, {}))
    at = {}
    for r in records:
        if 'mark' in r['flags']:
            at.setdefault(r['mark'], r['i'])
    checks = []
    for phase, t in trim.items():
        if t not in seen_of:
            put(f'obs_{t}_trim', 'NA', 'server', f'{t} was not published (pin_{t} says why): no trim line judged')
            continue
        _, seen, blocks, trims, cut, got, row = seen_of[t]
        before = status_of(text_of(f'{phase}-status.txt'))
        after = status_of(text_of(f'{phase}-after-status.txt'))
        failed = seen.failed()
        bad = {'nodeb': [f'node B failed at {failed}: {seen.text()}'] if failed else [],
               'trimmed': judge_trimmed(blocks, got, cut),
               'whole': judge_whole(before, after)}
        good = {'nodeb': seen.text(),
                'trimmed': f'{len(blocks)} blocks of {phase}\'s files, trimmed before the rewind, read as written '
                           f"in node B's image of snap/{t}",
                'whole': f"uploaded_whole {before.get('uploaded_whole')} before the rewind, "
                         f"{after.get('uploaded_whole')} once {t} was published"}
        rests = {'nodeb': 'kernel and server', 'trimmed': 'server', 'whole': 'server'}
        pins = {'nodeb': f'pin_{t}_nodeb', 'trimmed': f'pin_{t}_trimmed_as_written',
                'whole': f'pin_{t}_whole_after_rewind'}
        for k in ('nodeb', 'trimmed', 'whole'):
            if plant is None:
                holds(pins[k], bad[k], rests[k], good[k])
                continue
            verdict = nodeb_control(seen) if k == 'nodeb' else 'CAUGHT' if bad[k] else 'SAME'
            ok = verdict == want[k]
            put(f'ctl_{plant}_{k}', verdict, 'check',
                f"{'; '.join(bad[k]) or good[k]} (expected: {want[k]}{'' if ok else '; DIFFERS'})")
            rc = max(rc, 0 if ok else 1)
        top = text_of(f'{phase}-top.txt').strip()
        if not top.isdigit():
            raise RigError(f'{phase}-top.txt: not a group: {top!r}')
        group = row['group'] if isinstance(row, dict) else None
        holds(f'pin_{t}_above_top', [] if group is not None and group > int(top) else
              [f"snap/{t}'s cut is of group {group if group is not None else 'none'}, not above the top {top}"],
              'server', f"snap/{t}'s cut is of group {group}, above the abandoned history's top {top}")
        put(f'obs_{phase}_discards', 'INFO', 'server', 'at the export: ' + ', '.join(
            f"{k} {before.get(k, 'none')}" for k in ('discard_ops', 'discard_blocks', 'upload_discard_holes',
                                                    'upload_discard_saved_blocks', 'cuts_held', 'cuts_abandoned')))
        checks.append((phase, t, blocks, trims, cut))
    planted = sorted(set(PLANTED.findall(text_of('serve.log', need=False))))
    premise('premise_plant', planted == ([plant] if plant else []),
            f"serve.log plants {', '.join(planted) or 'nothing'}"
            + (f': the control of {plant}' if plant else ': the daemon as built'))
    for phase, t in trim.items():
        g = text_of(f'{phase}-txg', need=False).strip()
        bad = landed_at(text_of(f'{phase}-labels.txt', need=False), int(g)) if g.isdigit() else \
            [f'{phase}-txg: not a group: {g!r}']
        premise(f'premise_{t}_imported_at_t', not bad, '; '.join(bad) or
                f"group {g}'s uberblock in the labels before `import -T {g}`: the pool imported is {phase}'s T")
    for phase, t, blocks, trims, cut in checks:
        upto = f"cut {cut['number']}" if cut else "the log's end"
        if cut is not None:
            which, back = ('session-K-ready', r'session-\d+-ready') if phase == 'a' else ('b-up', 'b-up')
            since = min((i for m, i in at.items() if re.fullmatch(back, m) and i > at[f'{phase}-rewind']), default=None)
            if since is None:
                raise RigError(f"no mark {which} after {phase}'s rewind in marks.tsv")
            uncommitted = set()
            first = next((c['number'] for c in dcuts if c['prefix'] > at[f'{phase}-rewind']), None)
            if phase == 'a' and first is not None:
                was = cut_daemon_check.read_row(text_of('a-holed-row.txt'), 'a-holed-row.txt')['cut']
                if was is not None:
                    uncommitted = before_a_commit(text_of('rows.tsv', need=False), dcuts, was[0], int(first))
            bad = passed_over(dcuts, int(text_of(f'{phase}-txg')), at[f'{phase}-rewind'], since, cut['number'],
                              uncommitted)
            # Those left out: whole again all the same, so say what the pins
            # of the content do not show then.
            early = [w for w in passed_over(dcuts, int(text_of(f'{phase}-txg')), at[f'{phase}-rewind'], since,
                                            cut['number']) if w not in bad]
            premise(f'premise_{t}_no_group_passed_over', not bad, '; '.join(bad) or
                    f"no cut from {'the import' if phase == 'a' else 'the store'}'s return to cut {cut['number']} passed "
                    "over an abandoned group" + (
                        f" once one could be committed. Before that, {'; '.join(early)}. So {t}'s content and the count of "
                        "whole cuts do not show that the rewind's first cut was whole" if early else
                        ": no later whole cut mended the rewind's"))
        premise(f'premise_{t}_trimmed_blocks', bool(blocks),
                f"{len(blocks)} blocks written while {phase}'s files were, discarded after and before the rewind, "
                f'and not written or discarded again up to {upto}')
        if phase == 'a':
            row = cut_daemon_check.read_row(text_of('a-holed-row.txt'), 'a-holed-row.txt')['cut']
            bad = hole_committed(dcuts, max(trims.values()), at['a-rewind'], row)
            premise(f'premise_{t}_hole_committed', not bad, '; '.join(bad) or
                    f"node B's row named cut {row[1]} before the export: the trim's holes were committed before the "
                    'rewind')
        else:
            bad = stall_held(status_of(text_of('b-down-status.txt')), status_of(text_of('b-status.txt')),
                             status_of(text_of('b-rewound-status.txt')), at.get('b-down'), min(trims.values()))
            premise(f'premise_{t}_held_through_the_rewind', not bad, '; '.join(bad) or
                    'nothing committed from the store\'s stop until the rewound pool was at the abandoned top, cuts held '
                    'at the export, and the trim after the stop: its discards were never let go before the rewind')
    return rc


def counted_back(before, after):
    """The statuses around an import that read an older state's root ->
    [what is wrong]: BACK_KEY must have grown."""
    b, a = before.get(BACK_KEY, ''), after.get(BACK_KEY, '')
    if not (b.isdigit() and a.isdigit()):
        raise RigError(f'{BACK_KEY} before the import {b or "none"}, after it {a or "none"}: a daemon from before '
                       'status version 33')
    return [] if int(a) > int(b) else [f'{BACK_KEY} {b} before the import and {a} after it: not known as going back']


def first_cut_after(instances, since):
    """The first cut line after the monotonic ns SINCE -> (number, group,
    the highest group of the cut lines before it, or None), or None."""
    top = None
    for inst in instances:
        for ln in inst['lines']:
            if ln['event'] == 'cut' and ln['sectors'].isdigit() and ln['result'].isdigit():
                if ln['ns'] > since:
                    return int(ln['sectors']), int(ln['result']), top
                top = int(ln['result']) if top is None else max(top, int(ln['result']))
    return None


def import_window(marks, instances, name):
    """The import that the mark NAME comes before (MARKS: (ns, name)) ->
    (from, to), monotonic ns: from that mark to the import's end, the
    first cut line after it or the mark session-K-ready, whichever comes
    first. What an import reads to choose its state it reads before both."""
    since = next((ns for ns, m in marks if m == name), None)
    if since is None:
        raise RigError(f'no mark {name} in marks.tsv')
    ends = [ns for ns, m in marks if ns > since and re.fullmatch(r'session-\d+-ready', m)]
    ends += [ln['ns'] for inst in instances for ln in inst['lines'] if ln['event'] == 'cut' and ln['ns'] > since]
    if not ends:
        raise RigError(f'no cut and no mark session-K-ready after the mark {name}: the import has no end')
    return since, min(ends)


def read_root_of(reads, window, group):
    """Whether the import in WINDOW (import_window) opened GROUP, by READS
    (import_reads.passes): its first root read that is not of the newest
    state is of GROUP -> (so, what it read)."""
    went = [(kind, of) for ns, kind, of, _, _ in reads if window[0] < ns < window[1]]
    back = next((read for read in went if read[0] != 'newest'), None)
    return back == ('older', group), \
        ', '.join(f'{kind} {of}' if of is not None else kind for kind, of in went[:4]) or 'no state'


def back_lines(name, ends, instances, dev_bytes, marks, text_of, put, holds, premise):
    """The lines of the courses that go back by one group (BACKS), through
    main's PUT, HOLDS and PREMISE -> the exit that a control asks for (1
    where one of its lines is not CAUGHT). MARKS: marks.tsv's text."""
    t, control = BACKS[name], name in BACK_CONTROLS
    before, after = status_of(text_of('back-status.txt')), status_of(text_of('back-after-status.txt'))
    end = ends.get(f'{t}-end', '')
    judged = {'refused': [] if end.startswith('refused rewound') else [f'{t} ended {end!r} after the import'],
              'counted': counted_back(before, after)}
    good = {'refused': f'{t}, which waited across the import, ended {end!r}',
            'counted': f'{BACK_KEY} {before.get(BACK_KEY)} before the import, {after.get(BACK_KEY)} after it'}
    if name.startswith('plist'):
        judged['whole'] = judge_whole(before, after)
        good['whole'] = (f"uploaded_whole {before.get('uploaded_whole')} before the import, "
                         f"{after.get('uploaded_whole')} once l2 was published")
    else:
        b, a = status_of(text_of('a-status.txt')), status_of(text_of('a-after-status.txt'))
        judged['return_counted'] = counted_back(b, a)
        good['return_counted'] = f'{BACK_KEY} {b.get(BACK_KEY)} before the import back, {a.get(BACK_KEY)} after it'
    rc = 0
    for k, bad in judged.items():
        if not control:
            holds(f'pin_back_{k}', bad, 'server', good[k])
            continue
        put(f'ctl_{BACK_PLANT}_{k}', 'CAUGHT' if bad else 'SAME', 'check',
            f"{'; '.join(bad) or good[k]} (expected: CAUGHT{'' if bad else '; DIFFERS'})")
        rc = rc if bad else 1
    if name.startswith('plist'):            # pback's is trim_lines'
        planted = sorted(set(PLANTED.findall(text_of('serve.log', need=False))))
        premise('premise_plant', planted == ([BACK_PLANT] if control else []),
                f"serve.log plants {', '.join(planted) or 'nothing'}")
        listed = text_of('back-list.txt')
        premise('premise_back_listed', re.search(r'^\s*pool: \S', listed, re.M) is not None,
                f'`zpool import` before the import said: {flat(listed)[:200] or "nothing"}')
    top = text_of('back-top.txt').strip()
    if not top.isdigit():
        raise RigError(f'back-top.txt: not a group: {top!r}')
    top = int(top)
    txgs = label_txgs(text_of('back-labels.txt'))
    premise('premise_back_by_one_group', bool(txgs) and max(txgs) == top and top - 1 in txgs,
            f'the labels before `import -T {top - 1}` had groups {", ".join(map(str, sorted(set(txgs))[-4:])) or "none"}: '
            f'the newest {top}, and the one before it')
    marks = cut_daemon_check.read_marks(marks)
    window = import_window(marks, instances, 'back-rewind')
    lines = [ln for inst in instances for ln in inst['lines']]
    reads = import_reads.passes(lines, dev_bytes)
    ok, went = read_root_of(reads, window, top - 1)
    premise('premise_back_read_the_older_root', ok,
            f'from the mark back-rewind to that import\'s end the request log has root reads of {went}: the first not '
            f'of the newest must be of group {top - 1}')
    if name.startswith('pback'):
        t = text_of('a-txg').strip()
        if not t.isdigit():
            raise RigError(f'a-txg: not a group: {t!r}')
        ok, went = read_root_of(reads, import_window(marks, instances, 'a-rewind'), int(t))
        premise('premise_back_return_read_the_older_root', ok,
                f'from the mark a-rewind to that import\'s end the request log has root reads of {went}: the first not '
                f'of the newest must be of group {t}')
    if name.startswith('plist'):
        ended = [ns for ns, m in marks if m.endswith('-end') and ns < window[0]]
        listing = [kind for ns, kind, _, _, _ in reads if ended and ended[-1] < ns < window[0]]
        premise('premise_back_listing_read_the_newest_root', listing[-1:] == ['newest'],
                f'between the export and the import the request log has root reads of: {", ".join(listing) or "none"}')
    cut = first_cut_after(instances, window[0])
    premise('premise_back_numbers_do_not_show_it', cut is not None and cut[2] is not None and cut[1] > cut[2],
            'no cut was counted after the import' if cut is None else
            f'the first cut after the import, {cut[0]}, is of group {cut[1]}, the highest before it {cut[2]}')
    return rc


def status_of(text):
    out = {}
    for ln in text.splitlines():
        k, _, v = ln.partition(' ')
        out.setdefault(k, v)
    return out


def main():
    if len(sys.argv) not in (6, 7):
        sys.exit(__doc__)
    name, rdir, log = sys.argv[1:4]
    t0 = time.monotonic()
    lines = []

    def put(key, verdict, rests, detail):
        lines.append(f'{key}\t{verdict}\t{flat(f"[{rests}] {detail}")}')
        print(f'{name}: {key}: {verdict}: [{rests}] {flat(detail)}', flush=True)

    rc = 0

    def holds(key, bad, rests, good):
        nonlocal rc
        if bad:
            rc = max(rc, 1)
            put(key, 'FAILED', rests, '; '.join(bad))
        else:
            put(key, 'ok', rests, good)

    def premise(key, ok, detail):
        put(key, 'ok' if ok else 'ERROR', 'rig', detail)
        if not ok:
            raise RigError(f'{key}: {detail}')

    def text_of(fn, need=True):
        p = os.path.join(rdir, fn)
        if not os.path.exists(p):
            if need:
                raise RigError(f'no {fn}')
            return ''
        with open(p, errors='replace') as f:
            return f.read()

    try:
        if name not in COURSES:
            raise RigError(f'not a publish course: {name}')
        nb = nodeb_check.NodeB(rdir, None)
        vol = f'cut-{name}'
        ends = read_ends(text_of('ends.tsv'))
        for label, ok, answer, allowed in judge_ends(name, ends):
            holds(f'pin_answer_{label}', [] if ok else [f'answered {answer!r}, not {" or ".join(allowed)}'],
                  'server', f'answered {answer!r}')
        published = read_published(text_of('published.tsv', need=bool(PUBLISHED[name])))
        torn = []
        with open(log, errors='replace') as f:
            instances = cut_daemon_check.parse_log(f.read(), torn)
        cuts = cut_lines(instances)
        put('obs_cuts', 'INFO', 'server', f'{len(cuts)} cut lines in {len(instances)} instances'
            + (f', {len(torn)} line(s) cut short by a kill' if torn else ''))
        # The watcher's own verdict (cut-record.sh's watcher_end lets the
        # recording go on to the check): node B could not read head's
        # content. Every course uploads, so every course has a watcher.
        watch = text_of('watch.log').splitlines()
        if not watch:
            raise RigError('the watcher wrote no line to watch.log')
        err = [ln.split('\t', 1)[-1] for ln in watch if '\tERROR ' in ln]
        if err:
            raise RigError(f'the watcher: {err[0]}')
        bad = [ln.split('\tVERDICT ', 1)[1] for ln in watch if '\tVERDICT ' in ln]
        holds('pin_watcher_reads', bad, 'kernel and server',
              f'node B read the content of every cut the watcher found at head ({len(watch)} lines)')

        def snap_row(t, out=None):
            args = ['snap-row', '--volume', vol, '--snapshot', t] + (['--out', out] if out else [])
            rc_, text = nb.tool_run(args)
            if rc_:
                raise RigError(f'skyzfs-nodeb snap-row {t}: exit {rc_}: {flat(text)[-300:]}')
            got = read_snap_row(text)
            if out and os.path.exists(out):
                with open(out, 'rb') as f:
                    got['fetched'] = f.read()
            return got

        controlled = False
        carried = {}
        # The trim courses: the request log's records with the rig's
        # marks (one daemon instance), and what node B read of each case.
        trim = TRIM_PHASES.get(name, {})
        trim_seen = {}
        if trim:
            records, dcuts = cut_daemon_check.records_of(
                cut_daemon_check.log_lines(instances),
                cut_daemon_check.read_marks(text_of('marks.tsv')))
        for t, label in PUBLISHED[name].items():
            req = published.get(t)
            if req is None:
                raise RigError(f'no request of {t} in published.tsv')
            commit = done_commit(ends[label])
            if commit is None:
                put(f'pin_{t}', 'FAILED', 'server', f'not published: {label} answered {ends[label]!r}')
                rc = max(rc, 1)
                continue
            with open(req['manifest'], 'rb') as f:
                sent = f.read()
            got = snap_row(t, os.path.join(nb.dir, f'manifest-{t}.got'))
            bad = judge_row(got, req, commit)
            row = got.get('row')
            carried[t] = row
            holds(f'pin_{t}_row', bad, 'server',
                  f"snap/{t} and its row on {commit[:12]}: cut {row['number']} of group {row['group']} "
                  f"(asked after {req['after']}, G {req['group']}, the snapshot's createtxg {req['txg']})"
                  if not bad else '')
            if isinstance(row, dict):
                holds(f'pin_{t}_manifest', judge_manifest(got, sent), 'server',
                      f'{len(sent)} bytes, the row\'s length and hash, the bytes sent')
                holds(f'pin_{t}_cut', judge_cut(cuts, row), 'server',
                      f"cut {row['number']} of group {row['group']} opens as itself in the request log")
            look = LOOKS.get(name, {}).get(t)
            if look is not None:
                holds(f'pin_{t}_look', judge_look(ends[look], row), 'server',
                      f'{look} names the row node B read: its commit, state, cut, group and manifest')
            if name == 'pplain' and t == 't1':
                again = done_commit(ends['t1-again-end'])
                holds('pin_asking_twice_is_once', [] if again == commit else
                      [f't1 asked again was done on {str(again)[:12]}, the first on {commit[:12]}'], 'server',
                      'asked again with the same request: done on the same commit')
            if name == 'pplain' and t == 't4':
                below = counted_between(cuts, req['after'], req['txg'], req['group'])
                premise('premise_t4_cuts_below_g', bool(below),
                        f"{len(below)} cuts counted after C = {req['after']} of groups {req['txg']} to "
                        f"{req['group'] - 1}, below the G asked: the publish passed over them")
            want = nodeb_check.read_sums(sent.decode(errors='replace'))
            if not want:
                raise RigError(f'the manifest of {t} lists no file')
            if t in trim.values():
                # zdb first: a control's image, damaged by its plant, is
                # never imported (nodeb_check, #201's B9). Judged below.
                seen = nb.verify(vol, f'snap/{t}', t, want,
                                 damaged=TRIM_CONTROLS.get(name, (None, {}))[1].get('nodeb') == 'CAUGHT',
                                 userland_first=True)
                phase = next(p for p, q in trim.items() if q == t)
                blocks, trims, cut = trim_case(records, dcuts, phase, row['number'] if isinstance(row, dict) else -1)
                trim_seen[t] = (phase, seen, blocks, trims, cut, image_hashes(nb.image, blocks), row)
            else:
                seen = nb.verify(vol, f'snap/{t}', t, want, damaged=False)
                failed = seen.failed()
                holds(f'pin_{t}_nodeb', [f'node B failed at {failed}: {seen.text()}'] if failed else [],
                      'kernel and server', seen.text())
            if name == 'pplain' and not controlled and isinstance(row, dict):
                controlled = True
                for key, bad_ in (('ctl_below', judge_row(got, dict(req, group=row['group'] + 1), commit)),
                                  ('ctl_commit', judge_row(got, req, other_commit(commit)))):
                    put(key, 'CAUGHT' if bad_ else 'MISSED', 'check', '; '.join(bad_) or 'the pin held')
                    rc = max(rc, 0 if bad_ else 1)
                wrong = dict(want)
                k0 = sorted(wrong)[0]
                wrong[k0] = ('0' if wrong[k0][0] != '0' else '1') + wrong[k0][1:]
                cseen = nb.verify(vol, f'snap/{t}', t, wrong, damaged=False)
                verdict, ok, _ = nodeb_check.control_verdict(cseen, ('files',))
                put('ctl_files', verdict.upper().replace(' ', '_'), 'check',
                    f'{k0} with another digest: {cseen.text()}{"" if ok else "; DIFFERS from caught at files"}')
                rc = max(rc, 0 if ok else 1)
        for t in ABSENT.get(name, ()):
            got = snap_row(t)
            holds(f'pin_{t}_absent', [w for w, there in (('a ref snap/T', got['ref'] is not None),
                                                          ('a row', got['row'] is not None)) if there],
                  'server', f'no snap/{t} and no row')
        if trim:
            # Called first: its pins set rc through holds as it goes.
            ctl = trim_lines(name, trim, trim_seen, records, dcuts, text_of, put, holds, premise)
            rc = max(rc, ctl)
        if name in BACKS:
            ctl = back_lines(name, ends, instances, int(sys.argv[5]), text_of('marks.tsv'), text_of, put, holds,
                             premise)
            rc = max(rc, ctl)
        if name == 'pkill':
            tw, tk = published.get('tw'), published.get('tk')
            if tw is None or tk is None:
                raise RigError('no request of tw or tk in published.tsv')
            pid, past = withdrawn_past(instances, 'tw', tw['group'])
            row = cut_daemon_check.read_row(text_of('tw-row.txt'), 'tw-row.txt')['cut']
            committed = row is not None and row[0] == tw['state'] and row[1] > tw['after'] and \
                (row[1], row[2]) in past
            premise('premise_tw_committed_past_g', committed,
                    f"instance {pid or 'none'} answered tw's withdrawal, then counted {len(past)} cuts of group "
                    f"{tw['group']} or later that open as itself, and node B's row named cut "
                    f"{row[1] if row else 'none'} of group {row[2] if row else 'none'}"
                    + (': a commit that would have made tw' if committed else ', not one of them'))
            holds('pin_tw_withdrawn_status', exact_counts(status_of(text_of('tw-status.txt')), TW_STATUS),
                  'server', 'after the withdrawal and that commit: ' +
                  ', '.join(f'{k} {v}' for k, v in TW_STATUS.items()))
        if name == 'prewind':
            # The premise is of the first ask, whatever it was answered
            # (pin_answer_r1 judges the answer); the request judged is the
            # one asked anew.
            r1 = read_published(text_of('published.tsv'), first=True).get('r1')
            if r1 is None:
                raise RigError('no request of r1 in published.tsv')
            if published['r1'] == r1:
                raise RigError('r1 was not asked anew: its last request in published.tsv is its first')
            found, grounds = rewind_cuts(instances, r1['after'], asked_line('r1', r1['after']))
            premise('premise_r1_asked_after_a_rewind_cut', found and bool(grounds),
                    'no line of r1\'s ask in the request log' if not found else
                    f"cuts counted after C = {r1['after']} before r1 was asked, not above the groups before them: "
                    + (', '.join(f'{n} of group {g} (the top before it {t})' for n, g, t, _ in grounds) or 'none'))
            held = status_of(text_of('rewind-status.txt')).get('cuts_held', '')
            premise('premise_held_at_rewind', held.isdigit() and int(held) > 0,
                    f'cuts held with object storage down, at the rewind: {held or "none"}')
            cut = cut_daemon_check.read_row(text_of('rewind-row.txt'), 'rewind-row.txt')['cut']
            got = snap_row('r1')
            named = got['row']['number'] if isinstance(got.get('row'), dict) else None
            top = text_of('rewind-top.txt').strip()
            if not top.isdigit():
                raise RigError(f'rewind-top.txt: not a group: {top!r}')
            group = got['row']['group'] if isinstance(got.get('row'), dict) else None
            holds('pin_r1_above_top', [] if group is not None and group > int(top) else
                  [f"r1's cut is of group {group if group is not None else 'none'}, not above the top {top}"],
                  'server', f"r1 asked anew was made by a cut of group {group}, above the abandoned history's "
                  f"top {top}")
            bad = rewind_committed(cuts, cut, r1, named)
            premise('premise_rewind_cut_committed', not bad,
                    '; '.join(bad) if bad else
                    f"cut {cut[1]} of group {cut[2]}, counted after C = {r1['after']} at G = {r1['group']} or "
                    f"later, opens only as a rewind and was committed after the ask; r1 was made by cut {named}")
        if name == 'prewindf':
            f1 = published.get('f1')
            if f1 is None:
                raise RigError('no request of f1 in published.tsv')
            damage = text_of('rewind-f.txt')
            zeroed = damage.split()[1] if damage.startswith('zeroed ') and len(damage.split()) > 1 else ''
            premise('premise_f1_import_f', zeroed.isdigit() and int(zeroed) > 0 and
                    any(ln in ('imported with -F', 'imported with -FX') for ln in damage.splitlines()),
                    flat(damage)[:300] or 'rewind-f.txt is empty')
            deadline = ask_deadline(text_of('agent.tsv'), 'f1')
            if deadline is None:
                raise RigError('no publish of f1 in agent.tsv')
            _, grounds = rewind_cuts(instances, f1['after'])
            within = [g for g in grounds if g[3] <= deadline]
            premise('premise_f1_waited_across_a_rewind_cut', bool(within),
                    f"cuts counted after C = {f1['after']} within f1's expiry, not above the groups before them: "
                    + (', '.join(f'{n} of group {g} (the top before it {t})' for n, g, t, _ in within) or 'none')
                    + (f'; {len(grounds) - len(within)} more after the expiry' if len(grounds) > len(within) else ''))
            holds('pin_f1_ended_after_the_rewind_cut', judge_ended(instances, 'f1', within[0][3]), 'server',
                  f'f1 ended `refused rewound` after cut {within[0][0]} of group {within[0][1]}, which the mark '
                  f'of rule (R) covers (the top before it {within[0][2]})')
        if name == 'prewindc':
            # The control's premise: the import was no rewind, by the cut
            # lines and the rig's marks (its return, session 2's ready),
            # up to c1's withdrawal, whatever the daemon answered there.
            c1 = published.get('c1')
            if c1 is None:
                raise RigError('no request of c1 in published.tsv')
            ready = [ns for ns, m in cut_daemon_check.read_marks(text_of('marks.tsv')) if m == 'session-2-ready']
            if not ready:
                raise RigError('no mark session-2-ready (the import\'s return) in marks.tsv')
            found, grounds = rewind_cuts(instances, c1['after'], withdraw_line('c1'))
            later = cuts_since(instances, c1['after'], ready[0], withdraw_line('c1'))
            premise('premise_c1_waited_across_a_plain_import', found and bool(later) and not grounds,
                    'no line of c1\'s withdrawal in the request log' if not found else
                    f"cuts counted after C = {c1['after']} once the import returned and before c1's withdrawal: "
                    + (', '.join(f'{n} of group {g}' for n, g in later) or 'none')
                    + ('; cuts not above the groups before them: '
                       + ', '.join(f'{n} of group {g} (the top before it {t})' for n, g, t, _ in grounds)
                       if grounds else '; none of them, nor any after C before, a ground of rule (R)'))
        if name == 'passist':
            # On the rig and the kernel alone (#145's F1): the agent's
            # records and the kstat, whatever the daemon answered.
            rows = read_assists(text_of('assist.tsv', need=False))
            marks = read_marks(text_of('accepted.tsv', need=False))
            txgs = text_of('a2-txgs.txt')
            mine = [r for r in rows if r['name'] == 'a1']
            if 'accepted' not in marks.get('a1', {}):
                premise('premise_a1_needed_the_assist', ends.get('a1', '').startswith('refused '),
                        f"a1 was never accepted (it ended {ends.get('a1')!r}): "
                        + ('no case to make, and pin_answer_a1 judges the refusal'
                           if ends.get('a1', '').startswith('refused ') else 'and was not refused'))
            else:
                a1 = published.get('a1')
                if a1 is None:
                    raise RigError('a1 was accepted and has no request in published.tsv')
                premise('premise_a1_needed_the_assist', *a1_premise(a1['group'], marks['a1'], mine, txgs))
            faults, slow = assists_paced(rows, marks)
            for t, early in faults:
                premise(f'premise_{t}_assists_at_the_decided_pace', not early,
                        '; '.join(early) or f"{t}'s assists from {marks[t]['accepted'][2]} s after its "
                        f'acceptance, {publish_agent.ASSIST_BURST} at first, then spaced, none early')
            put('obs_assist_gap_over_3x', 'INFO', 'rig', '; '.join(slow) or
                'no gap of the assists over 3 times its decided value (first, burst, spaced, end)')
            holds('pin_assist_writes_a_group',
                  [f"assist {k + 1} ({r['name']}, V {r['value']}): newest group that wrote "
                   f"{r['before']} before the set, "
                   f"{r['after']} after the sync" for k, r in enumerate(rows) if r['after'] <= r['before']],
                  'kernel', f'each of {len(rows)} assists (a `zfs set` with a new value, then `zpool sync`, '
                  'nothing written) brought the pool\'s newest group that wrote past where it was')
            row = carried.get('a1')
            if isinstance(row, dict):
                by = [k + 1 for k, r in enumerate(mine) if r['before'] < row['group'] <= r['after']]
                put('obs_a1_cut', 'INFO', 'server',
                    f"cut {row['number']} of group {row['group']} carried a1: "
                    + (f'a group assist {by[0]} wrote' if by else 'a group no assist wrote'))
            a2 = [r for r in rows if r['name'] == 'a2']
            if not ends.get('a2', '').startswith('pending after'):
                put('obs_assist_pace', 'NA', 'server',
                    f"a2 ended {ends.get('a2')!r}, not `pending after`: pin_answer_a2 judges that, and there is "
                    'no pace to read')
            else:
                premise('premise_a2_assisted', len(a2) >= 2, f'a2 was assisted {len(a2)} times')
                p = assist_pace(a2, cut_times(instances), status_of(text_of('a2-status-before.txt', need=False)),
                                status_of(text_of('a2-status-after.txt', need=False)),
                                requests_span(text_of('agent.tsv'), 'a2'), txgs)
                ups = (f"between the statuses around a2's publish ({p['flow_s']} s of requests) it uploaded "
                       f"{p['uploaded']} cuts ({p['uploads_per_min']} a minute) and {p['blocks']} blocks "
                       f"({p['blocks_per_min']} a minute)" if not p['lacks'] else
                       f"no upload figures: the statuses around a2's publish lack {', '.join(p['lacks'])}")
                put('obs_assist_pace', 'INFO', 'kernel and server',
                    f"a2, never carried: {p['assists']} assists in {p['seconds']} s ({p['assists_per_min']} a "
                    f"minute); the pool committed {p['groups']} groups that wrote over them ({p['groups_per_min']} "
                    f"a minute) and {p['empty']} that wrote nothing; the `zfs set` "
                    f"wrote a group in {p['set_wrote']} of them and the `zpool sync` after it in "
                    f"{p['sync_wrote']}; the daemon counted {p['cuts']} cuts between the first and the last "
                    f"({p['cuts_per_min']} a minute); " + ups)
        if name in KILLED:
            t = KILLED[name]
            kill = text_of('kill.tsv').strip()
            serve = text_of('serve.log', need=False)
            premise(f'premise_{t}_killed_by_the_hook', kill == 'killed_rc\t137' and KILLED_BY[name] in serve,
                    f"{flat(kill)}; serve.log {'has' if KILLED_BY[name] in serve else 'lacks'} "
                    f"'{KILLED_BY[name]}'")
        if name == 'pkillret':
            before = read_snap_row(text_of('k1-before.txt'))
            done = done_commit(ends.get('k1', ''))
            holds('pin_k1_there_before_the_retire',
                  [] if done is not None and before['ref'] is not None and before['ref'][0] == done
                  and before['row'] is not None else
                  [f"done names {str(done)[:12]}; before the retire node B read snap/k1 "
                   f"{'on ' + before['ref'][0][:12] if before['ref'] else 'none'}, "
                   f"row {'there' if before['row'] is not None else 'none'}"],
                  'server', 'node B read snap/k1 and its row on the commit done named, before the retire '
                  '(the read between the kill and the take-over can see it)')
            got = read_snap_row(text_of('k1-between.txt'))
            seen = (f"snap/k1 {'on ' + got['ref'][0][:12] if got['ref'] else 'none'}, "
                    f"row {'there' if got['row'] is not None else 'none'} after the kill")
            # The hook's line (premise_k1_killed_by_the_hook) is printed
            # only once the retire's transaction landed, and one
            # transaction deletes both: a ref or a row left, torn or
            # whole, is the server's (#178's D2).
            holds('pin_k1_retired_whole', [] if got['ref'] is None and got['row'] is None else [seen], 'server',
                  'no snap/k1 and no row after the kill: the ref and its row went together')
        if name in RETIRES:
            seen = retire_lines(instances)
            holds('pin_retire_lines', judge_retire_lines(seen, RETIRES[name], ends), 'server',
                  'the request log\'s retire lines by instance: '
                  + ' | '.join(', '.join(f'{t} {a}' for t, a, _ in inst) or 'none' for inst in seen)
                  + '; each names the commit asked, and a refusal `other` the one snap/T named')
        if name == 'pretire':
            commit = done_commit(ends.get('e1', ''))
            other = re.findall(r'\b[0-9a-f]{64}\b', ends.get('e1-other', ''))
            holds('pin_e1_other_names_its_own', [] if commit is not None and other == [commit] else
                  [f"refused other names {', '.join(c[:12] for c in other) or 'no commit'}, e1 was done on "
                   f"{str(commit)[:12]}"], 'server', 'refused `other`, naming the commit snap/e1 names')
            kept = ends.get('e1-kept', '')
            holds('pin_e1_kept', [] if commit is not None and kept.startswith(f'snap commit={commit} ') else
                  [f'e1-kept answered {kept[:60]!r}, not snap/e1 on {str(commit)[:12]}'], 'server',
                  'after the refusal, a look reads snap/e1 on its commit')
            holds('pin_e1_not_listed', judge_listed(text_of('refs-after.txt'), {'snap/e1': None},
                                                    {'snap/e2': done_commit(ends.get('e2', ''))}),
                  'server', 'node B lists no snap/e1 after its retire, and snap/e2 on its commit')
            holds('pin_progress_commits', judge_progress(ends, {'e1-progress': 'e1', 'e2-progress': 'e2'}),
                  'server', '`progress` reads done on the commit each publish was done on')
        if name in BETWEEN:
            t, there = BETWEEN[name]
            got = read_snap_row(text_of(f'{t}-between.txt'))
            is_there = got['ref'] is not None or got['row'] is not None
            if there:
                premise(f'premise_{t}_landed', is_there,
                        f'snap/{t} {"was" if is_there else "was not"} there after the kill (the hook after the '
                        'transaction)')
                end = done_commit(ends.get(PUBLISHED[name][t], ''))
                holds(f'pin_{t}_found', [] if got['ref'] is not None and got['ref'][0] == end else
                      [f"done names {str(end)[:12]}, the ref after the kill {got['ref'][0][:12] if got['ref'] else 'none'}"],
                      'server', 'asked anew, read on the commit that landed before the kill: found, not made anew')
            else:
                holds(f'pin_{t}_not_before_the_transaction', ['snap/T or its row after a kill before the '
                                                              'transaction'] if is_there else [], 'server',
                      f'no snap/{t} after a kill between the manifest\'s PUT and the transaction')
        if name in COUNTS:
            st = status_of(text_of('channel-status.txt'))
            for k, want in COUNTS[name].items():
                holds(f'pin_status_{k}', exact_counts(st, {k: want}), 'server', f'{k} {want}')
            mode = text_of('socket-mode.txt').strip()
            holds('pin_socket_mode', [] if mode == '600' else [f'the socket\'s mode is {mode or "unknown"}'],
                  'server', 'the socket is 0600 as the daemon made it')
    except RigError as e:
        put('rig_error', 'ERROR', 'rig', str(e))
        rc = 2
    except Exception as e:  # noqa: BLE001 -- anything else is the rig's too, not a verdict
        put('rig_error', 'ERROR', 'rig', f'{type(e).__name__}: {e}')
        rc = 2
    put('time', 'INFO', 'rig', f'{time.monotonic() - t0:.0f} s')
    with open(os.path.join(rdir, 'results.tsv'), 'a') as f:
        f.write(''.join(ln + '\n' for ln in lines))
    img = os.path.join(rdir, 'nodeb', 'img')
    if os.path.isdir(img):
        shutil.rmtree(img)
    sys.exit(rc)


if __name__ == '__main__':
    main()
