#!/usr/bin/env python3
"""Tests of the cut rig's check on the daemon (M2.T3, first stage) that
need no kernel: a recorded pool's fixture (tests/fixtures/pools) written
out as the daemon's request log would hold it, read back, and held to
the reference."""
import ast
import hashlib
import os
import re
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import cut_daemon_check as cdc  # noqa: E402
import test_cut_check  # noqa: E402
import cut_ref  # noqa: E402
from cut_check import RigError  # noqa: E402

FIXTURES = os.path.join(HERE, '..', 'fixtures', 'pools')
PID = '4242'


def syn(i, b):
    """A write's stand-in hash of block b: the fixtures keep the bytes of
    label writes alone."""
    return hashlib.sha256(f'{i}:{b}'.encode()).digest()[:8].hex()


def syn_hashes(r):
    """An applied line's ninth column for fixture write r."""
    off, n = r['offset'], r['bytes']
    out = []
    for b in range(off // 4096, (off + n - 1) // 4096 + 1):
        out.append(syn(r['i'], b) if b * 4096 >= off and (b + 1) * 4096 <= off + n else '-')
    return ','.join(out)


def request_log(records, read, dev, cuts_at=None, start=True, stray_before=(), hashes=False):
    """A fixture's records as the daemon's request log, and the marks.

    A write: recv, label (where it touches a label), applied. A flush:
    recv, barrier, and a cut line where cuts_at {record: (txg, itself)}
    has one. A flush with data flushes before its data; a write with FUA
    is followed by the daemon's fua_flush. -> (log text, marks text,
    {record index of the fixture: barrier's tag and op}).

    stray_before: writes of the fixture that a stray flush is received
    after and reaches its barrier between their apply and their commit,
    as run 43676360281's stray recording had it. hashes: applied lines
    carry stand-in hashes (syn), and cut lines their numbers."""
    labels = cut_ref.label_offsets(dev)
    out, marks = [], []
    ns = 1000

    def line(event, tag, op='-', sector='-', sectors='-', result='-'):
        nonlocal ns
        ns += 10
        out.append(f'{ns}\t{PID}\t{event}\t{tag}\t{op}\t{sector}\t{sectors}\t{result}')

    if start:
        line('start', '0', result='64')
    cuts_at = cuts_at or {}
    counted = 0

    def barrier(r, op):
        line('recv', '1', 'flush', '0', '0')
        line('barrier', '1', op)
        nonlocal counted
        c = cuts_at.get((r['i'], op))
        if c:
            counted += 1
            line('cut', '1', op, 'itself' if c[1] else 'rewind', str(counted) if hashes else '-', str(c[0]))

    for r in records:
        flags = set(r['flags'])
        if 'mark' in flags:
            # between the lines before it and those after it
            ns += 5
            marks.append(f"{ns}\t{r['mark']}")
            continue
        if 'flush' in flags:
            barrier(r, 'flush')
        if 'discard' in flags and r['bytes']:
            line('recv', '2', 'discard', str(r['offset'] // 512), str(r['bytes'] // 512))
        elif cut_ref.is_write(r):
            sec, n = str(r['offset'] // 512), str(r['bytes'] // 512)
            line('recv', '3', 'write', sec, n)
            stray = r['i'] in stray_before
            if stray:
                line('recv', '63', 'flush', '0', '0')
            if cut_ref.touches_label(r['offset'], r['bytes'], labels):
                line('label', '3', 'write', sec, n, read(r).hex())
            if hashes:
                out.append(f'{ns + 1}\t{PID}\tapplied\t3\twrite\t-\t-\t-\t{syn_hashes(r)}')
                ns += 1
            else:
                line('applied', '3', 'write')
            if stray:
                line('barrier', '63', 'flush')
            line('commit', '3', 'write', sec, n, str(r['bytes']))
            if 'fua' in flags:
                barrier(r, 'fua_flush')
    return '\n'.join(out) + '\n', '\n'.join(marks) + ('\n' if marks else '')


def fixture(name):
    records, read, dev = cut_ref.read_fixture(os.path.join(FIXTURES, name))
    return records, read, dev


def daemon_cuts_of(records, read, dev):
    """The reference's cuts on the fixture, keyed as request_log's cuts_at."""
    ubs = cut_ref.scan(records, read, dev)
    cs, _ = cut_ref.cuts(records, ubs)
    op = cut_ref.opens(records, read, dev, cs)
    by_i = {r['i']: r for r in records}
    at = {}
    for c in cs:
        r = by_i[c['flush_record']]
        # a cut whose barrier is the fua_flush after a write
        kind = 'fua_flush' if ('fua' in r['flags'] and 'flush' not in r['flags']) or c['prefix'] == r['i'] + 1 \
            else 'flush'
        at[(c['flush_record'], kind)] = (c['txg'], op[c['n']]['itself'])
    return cs, at


class RoundTrip(unittest.TestCase):
    """A fixture through the daemon's log and back: the reference on the
    log's records is the reference on the fixture's."""

    def run_on(self, name):
        records, read, dev = fixture(name)
        cs, at = daemon_cuts_of(records, read, dev)
        text, marks = request_log(records, read, dev, at)
        inst = cdc.parse_log(text)
        self.assertEqual(len(inst), 1)
        recs, dcuts = cdc.records_of(inst[0]['lines'], cdc.read_marks(marks))
        rread = cdc.read_of(recs, dev)
        ubs = cut_ref.scan(recs, rread, dev)
        rcs, _ = cut_ref.cuts(recs, ubs)
        ref = cdc.reference(rcs, cut_ref.opens(recs, rread, dev, rcs))
        self.assertEqual([(c['txg']) for c in rcs], [c['txg'] for c in cs])
        ok, detail = cdc.compare(dcuts, ref)
        self.assertTrue(ok, detail)
        return recs, rread, dev, dcuts, ref, ubs

    def test_life(self):
        recs, _, _, dcuts, ref, _ = self.run_on('life')
        self.assertGreater(len(ref), 10)
        # the marks come through, in order
        names = [r['mark'] for r in recs if 'mark' in r['flags']]
        self.assertIn('session-1-begin', names)
        self.assertLess(names.index('session-1-begin'), names.index('session-1-end'))

    def test_rewind_has_cuts_that_do_not_open_as_themselves(self):
        _, _, _, dcuts, ref, _ = self.run_on('rewind')
        self.assertTrue(any(not r['itself'] for r in ref))
        self.assertTrue(any(not d['itself'] for d in dcuts))

    def test_every_control_is_caught(self):
        recs, rread, dev, dcuts, ref, ubs = self.run_on('life')
        barriers = [r['i'] for r in recs if 'flush' in r['flags']]
        wrongs = cdc.mutants(dcuts, barriers)
        self.assertEqual(set(wrongs), set(cdc.LISTS))
        for ctl, wrong in wrongs.items():
            ok, detail = cdc.compare(wrong, ref)
            self.assertFalse(ok, ctl)
        ecs, _ = cut_ref.cuts(recs, ubs, 'early')
        eref = cdc.reference(ecs, cut_ref.opens(recs, rread, dev, ecs))
        ok, detail = cdc.compare(dcuts, eref)
        self.assertFalse(ok, 'early')

    def test_each_list_is_told_by_what_it_names(self):
        """last and extra by the count alone, late by the instant alone (the
        review of #99, S1)."""
        recs, _, _, dcuts, ref, _ = self.run_on('life')
        wrongs = cdc.mutants(dcuts, [r['i'] for r in recs if 'flush' in r['flags']])
        for ctl in ('last', 'extra'):
            self.assertIn('the daemon counted', cdc.compare(wrongs[ctl], ref)[1], ctl)
        mid = len(dcuts) // 2
        late = wrongs['late'][mid]
        self.assertEqual((late['txg'], late['itself']), (dcuts[mid]['txg'], dcuts[mid]['itself']))
        self.assertGreater(late['prefix'], dcuts[mid]['prefix'])
        self.assertEqual(cdc.mutants([], []), {c: None for c in cdc.LISTS})
        self.assertIsNone(cdc.mutants(dcuts, [r['i'] for r in recs if 'flush' in r['flags']
                                              and r['i'] <= dcuts[mid]['prefix']])['late'])

    def test_the_rules_on_the_fixtures(self):
        """Each rule control is caught where EXPECTED says it must be, on the
        recordings of M2.T1 read through the daemon's log."""
        for name in ('life', 'rewind', 'multihost'):
            recs, rread, dev, dcuts, ref, ubs = self.run_on(name)
            for rule in cdc.RULES:
                rcs, _ = cut_ref.cuts(recs, ubs, rule)
                rref = cdc.reference(rcs, cut_ref.opens(recs, rread, dev, rcs))
                same = rule != 'early' and cdc.compare(rref, ref)[0]
                verdict = 'same' if same else ('missed' if cdc.compare(dcuts, rref)[0] else 'caught')
                want = cdc.EXPECTED[rule][name]
                self.assertIn(verdict, want if isinstance(want, tuple) else (want,), (name, rule))

    def test_the_premise_of_txg_alone_on_the_fixtures(self):
        """ctl_txg-alone's premise (repeated_groups) is met exactly where
        the rule gives other cuts than the design's: rewind's new history
        cuts group 51 again, multihost's stale writes carry groups seen,
        life repeats no group."""
        for name, want in (('life', []), ('rewind', [(29, 51)]), ('multihost', [(10, 11), (27, 27)])):
            recs, rread, dev, dcuts, ref, ubs = self.run_on(name)
            cs, taken = cut_ref.cuts(recs, ubs)
            self.assertEqual(cdc.repeated_groups(cs, taken), want, name)
            rcs, _ = cut_ref.cuts(recs, ubs, 'txg-alone')
            same = cdc.compare(cdc.reference(rcs, cut_ref.opens(recs, rread, dev, rcs)), ref)[0]
            self.assertEqual(same, not want, name)

    def test_a_flush_received_before_the_uberblock_was_applied(self):
        """Design §5.2 cuts at the first flush *received* after the mark.
        A stray flush received while an uberblock write was in the store
        and whose barrier comes after the write's apply carries no cut:
        the next flush does (run 43676360281, stray, both images). The
        flush placed at its barrier alone, as the check had it, cuts at
        the stray flush."""
        records, read, dev = fixture('life')
        cs, at = daemon_cuts_of(records, read, dev)
        first = cs[0]['ub_record']
        text, marks = request_log(records, read, dev, at, stray_before={first})
        recs, dcuts = cdc.records_of(cdc.parse_log(text)[0]['lines'], cdc.read_marks(marks))
        rread = cdc.read_of(recs, dev)
        ubs = cut_ref.scan(recs, rread, dev)
        rcs, _ = cut_ref.cuts(recs, ubs)
        ref = cdc.reference(rcs, cut_ref.opens(recs, rread, dev, rcs))
        ok, detail = cdc.compare(dcuts, ref)
        self.assertTrue(ok, detail)
        self.assertEqual(len(ref), len(cs))
        stray = [r['i'] for r in recs if 'flush' in r['flags'] and r.get('tag') == '63']
        self.assertEqual(len(stray), 1)
        self.assertNotEqual(ref[0]['prefix'], stray[0])
        # The negative: each flush one point, at its barrier.
        flat = [dict(r, received=False) for r in recs if 'receipt' not in r['flags']]
        for k, r in enumerate(flat):
            r['i'] = k
        fubs = cut_ref.scan(flat, cdc.read_of(flat, dev), dev)
        fcs, _ = cut_ref.cuts(flat, fubs)
        self.assertEqual(fcs[0]['flush_record'], [r['i'] for r in flat if r.get('tag') == '63' and 'flush' in r['flags']][0])

    def test_a_copy_applied_while_a_flush_carries_its_state(self):
        """A stray flush received after the first copy of a group's
        uberblock was applied, with its barrier after the second: it cuts
        the group at its own barrier, and the copy it carries past marks
        nothing, so the group is cut once (the review of #99, S5, its
        test_receipt.py)."""
        records, read, dev = fixture('life')
        cs, _ = daemon_cuts_of(records, read, dev)
        first = cs[0]
        copies = sorted({u['record'] for u in cut_ref.scan(records, read, dev)
                         if (u['txg'], u['rootbp']) == (first['txg'], first['rootbp'])})
        self.assertGreaterEqual(len(copies), 2)
        text, marks = request_log(records, read, dev, {}, stray_before={copies[1]})
        recs, _ = cdc.records_of(cdc.parse_log(text)[0]['lines'], cdc.read_marks(marks))
        rread = cdc.read_of(recs, dev)
        rcs, _ = cut_ref.cuts(recs, cut_ref.scan(recs, rread, dev))
        stray = [r['i'] for r in recs if 'flush' in r['flags'] and r.get('tag') == '63']
        self.assertEqual(len(stray), 1)
        self.assertEqual(rcs[0]['flush_record'], stray[0], "the stray flush carried the first copy's mark")
        self.assertEqual([c['txg'] for c in rcs], [c['txg'] for c in cs], 'each group is cut once')

    def test_a_mark_made_since_the_receipt_outlives_the_barrier(self):
        """A flush received before every copy of a group's uberblock was
        applied, whose barrier comes after the last copy, carries no mark;
        the mark the copies made is the next flush's to cut (the review of
        #99, S5: cut_ref.cuts's `mark = kept`)."""
        records, read, dev = fixture('life')
        cs, _ = daemon_cuts_of(records, read, dev)
        first = cs[0]
        copies = sorted({u['record'] for u in cut_ref.scan(records, read, dev)
                         if (u['txg'], u['rootbp']) == (first['txg'], first['rootbp'])})
        self.assertTrue(all(c < first['flush_record'] for c in copies))
        # The fixture reads a record's bytes by its number: the two added
        # records take numbers between their neighbours'.
        out = []
        for r in records:
            if r['i'] == copies[0]:
                out.append({'i': r['i'] - 0.5, 'flags': ['receipt'], 'offset': 0, 'bytes': 0, 'tag': '63'})
            out.append(r)
            if r['i'] == copies[-1]:
                out.append({'i': r['i'] + 0.5, 'flags': ['flush'], 'offset': 0, 'bytes': 0, 'tag': '63',
                            'received': True})
        rcs, _ = cut_ref.cuts(out, cut_ref.scan(out, read, dev))
        stray = [r['i'] for r in out if r.get('tag') == '63' and 'flush' in r['flags']]
        self.assertEqual([c['txg'] for c in rcs], [c['txg'] for c in cs])
        self.assertNotIn(stray[0], [c['flush_record'] for c in rcs])
        self.assertGreater(rcs[0]['flush_record'], stray[0])

    def test_guards_of_the_receipt(self):
        with self.assertRaises(ValueError):
            cut_ref.cuts([{'i': 0, 'flags': ['receipt'], 'tag': '1', 'offset': 0, 'bytes': 0},
                          {'i': 1, 'flags': ['receipt'], 'tag': '1', 'offset': 0, 'bytes': 0}], [])
        text = f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n2\t{PID}\tbarrier\t1\tflush\t-\t-\t-\n'
        with self.assertRaises(RigError):
            cdc.records_of(cdc.parse_log(text)[0]['lines'], [])

    def test_a_cut_line_with_no_barrier_before_it(self):
        text = f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n2\t{PID}\tcut\t1\tflush\titself\t-\t9\n'
        with self.assertRaises(RigError):
            cdc.records_of(cdc.parse_log(text)[0]['lines'], [])


def held_images(records, cs, op):
    """The images a right daemon would leave, built from a fixture's own
    records apart from the check's model: a write sets its blocks, a
    discard keeps them (R6). -> (held.tsv's cuts, {number: map's block
    hashes}, the image after the drain)."""
    image, at_rec, prev = {}, 0, {}
    written, blocks = [], {}
    for c in cs:
        while at_rec < c['prefix']:
            r = records[at_rec]
            if cut_ref.is_write(r):
                for b in range(r['offset'] // 4096, (r['offset'] + r['bytes'] - 1) // 4096 + 1):
                    image[b] = syn(r['i'], b)
            at_rec += 1
        changed = {b: h for b, h in image.items() if prev.get(b) != h}
        written.append({'number': c['n'], 'group': c['txg'], 'blocks': len(changed),
                        'opens': 'itself' if op[c['n']]['itself'] else 'rewind'})
        blocks[c['n']] = changed
        prev = dict(image)
    return written, blocks, dict(image)


START_STATUS = 'cuts 0\ncut_state begun\nintent_state begun\nintent_regions 128\nintent_named_at_start 128\n'


# bound and boundsparse (status version 17): the status once the first
# start was ready, and the one rec_bound reads while the first cut is
# held. The copies held are boundsparse's in 44378510338 (0.75 to 1 MiB).
FILLED_START = START_STATUS + 'cut_holes held\ncut_hole_chunks 0\n'
SPARSE_START = START_STATUS + 'cut_holes held\ncut_hole_chunks 8192\n'
FILLED_HELD = 'cuts_held 1\ncut_holes held\ncuts_abandoned 1\ncut_copied_bytes 4096\ncut_bound_bytes 268435456\n'
SPARSE_HELD = 'cuts_held 1\ncut_holes held\ncuts_abandoned 0\ncut_copied_bytes 917504\ncut_bound_bytes 268435456\n'


COMMITTED = '1\t> t1 held\n2\t> t2 release 1\n3\t< t2 ok (0 lines)\n'   # a release answered before every start


def holder_files(d, written, blocks, final, log=COMMITTED, held_final='9 9 uploading itself 3\n',
                 status_held='cuts_held 1\n', starts=(START_STATUS,), bound_held=None, before=None):
    """The holder's files in recording directory d, the status the rig
    read at each start (status-start-K.txt), and with bound_held the one
    rec_bound reads while the first cut is held (status-bound-held.txt)."""
    def w(fn, text):
        with open(os.path.join(d, fn), 'w') as f:
            f.write(text)
    for k, st in enumerate(starts):
        w(f'status-start-{k + 1}.txt', st)
    if before is not None:
        w('status-take-over-before.txt', before)
    w('holder.log', log)
    w('held.tsv', ''.join(f"{x['number']}\t{x['group']}\t{x['opens']}\t{x['blocks']}\t{x.get('asked', 1)}\t"
                          f"{x.get('asked', 1) + 1}\n" for x in written))
    # blocks: {number: map}, or a list of maps in written's order (numbers
    # that repeat across states, stage 2c)
    pairs = zip((x['number'] for x in written), blocks) if isinstance(blocks, list) else blocks.items()
    w('held-blocks.tsv', ''.join(f'{n}\t{b}\t{h}\n' for n, m in pairs for b, h in m.items()))
    w('held-image.tsv', ''.join(f'{b}\t{h}\n' for b, h in sorted(final.items())))
    w('held-final.txt', held_final)
    w('status-held.txt', status_held)
    if bound_held is not None:
        w('status-bound-held.txt', bound_held)


UNPLACED_WRITTEN = [{'number': 1, 'group': 5, 'opens': 'itself', 'blocks': 2},
                    {'number': 2, 'group': 6, 'opens': 'itself', 'blocks': 1}]


def unplaced_log(rewrite=False, rezero=False):
    """A write of block 1 (a) received, a write-zeroes over block 1
    received before it is applied (the store runs the write first, then
    the zeros; the model the other way), a write of block 2 (b), cut 1;
    then (rewrite) a write of block 1 (d) received after the
    write-zeroes, or (rezero) a write-zeroes of block 1 with nothing
    pending, a write of block 3 (c), cut 2 -> (records, cuts)."""
    a, b, c, dd = 'a' * 16, 'b' * 16, 'c' * 16, 'd' * 16
    text = (f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n'
            f'2\t{PID}\trecv\t3\twrite\t8\t8\t-\n3\t{PID}\trecv\t4\twrite_zeroes\t8\t8\t-\n'
            f'4\t{PID}\tapplied\t3\twrite\t-\t-\t-\t{a}\n5\t{PID}\tcommit\t4\twrite_zeroes\t8\t8\t0\n'
            f'6\t{PID}\trecv\t5\twrite\t16\t8\t-\n7\t{PID}\tapplied\t5\twrite\t-\t-\t-\t{b}\n'
            f'8\t{PID}\trecv\t1\tflush\t0\t0\t-\n9\t{PID}\tbarrier\t1\tflush\t-\t-\t-\n'
            f'10\t{PID}\tcut\t1\tflush\titself\t1\t5\n'
            + (f'11\t{PID}\trecv\t3\twrite\t8\t8\t-\n12\t{PID}\tapplied\t3\twrite\t-\t-\t-\t{dd}\n'
               if rewrite else '')
            + (f'11\t{PID}\trecv\t7\twrite_zeroes\t8\t8\t-\n12\t{PID}\tcommit\t7\twrite_zeroes\t8\t8\t0\n'
               if rezero else '')
            + f'13\t{PID}\trecv\t6\twrite\t24\t8\t-\n14\t{PID}\tapplied\t6\twrite\t-\t-\t-\t{c}\n'
            f'15\t{PID}\trecv\t1\tflush\t0\t0\t-\n16\t{PID}\tbarrier\t1\tflush\t-\t-\t-\n'
            f'17\t{PID}\tcut\t1\tflush\titself\t2\t6\n')
    return cdc.records_of(cdc.parse_log(text)[0]['lines'], [])


def ub_write(record, txg, taken='marks'):
    return {'record': record, 'txg': txg, 'taken': taken}


def ref_cut(n, record, txg):
    return {'n': n, 'ub_record': record, 'txg': txg}


class TxgAlonePremise(unittest.TestCase):
    """ctl_txg-alone states its premise: a cut of the design's on a group an
    earlier uberblock write carried. #320's run 49923936101 (rewind on
    ubuntu-26.04): rewound to 37, the old history wrote groups 38, 42 and
    51, the new one 39, 41, 43, 45, 48, 49 and 52 on, so the rule gave the
    design's cuts (SAME where the table wants CAUGHT); the green run
    49902095262 cut 51 again (cut 29) and was CAUGHT."""

    def test_repeated_groups(self):
        # 5 marks and is cut; its copies repeat; 7 marks and is overridden
        # by 6 before the flush; 6 is cut; later 5 (a new history) marks
        # and is cut again; 7 marks again, overridden by 8, which is cut
        taken = [ub_write(1, 0, 'group 0'), ub_write(2, 5), ub_write(3, 5, 'repeat'), ub_write(4, 7),
                 ub_write(5, 6), ub_write(6, 5), ub_write(7, 7), ub_write(8, 8)]
        cs = [ref_cut(1, 2, 5), ref_cut(2, 5, 6), ref_cut(3, 6, 5), ref_cut(4, 8, 8)]
        # plant: seen taken before the write's own group is looked at
        # lists every cut; plant: any mark of a group seen, cut or not,
        # lists the overridden 7 as well
        self.assertEqual(cdc.repeated_groups(cs, taken), [(3, 5)])
        self.assertEqual(cdc.repeated_groups(cs[:2] + cs[3:], taken), [])
        self.assertEqual(cdc.repeated_groups([], taken), [])

    def got(self, txg_alone):
        got = {c: ('caught', 'a list') for c in cdc.LISTS + ('early',)}
        got.update({c: ('same', f'the rule {c} gives the design\'s 9 cuts here') for c in cdc.RULES[1:]})
        got['txg-alone'] = txg_alone
        return got

    def line(self, name, txg_alone, repeats):
        return next(x for x in cdc.control_lines(self.got(txg_alone), name, repeats) if x[0] == 'ctl_txg-alone')

    def test_premise_not_met_is_info(self):
        same = ('same', "the rule txg-alone gives the design's 32 cuts here")
        key, v, detail, good = self.line('rewind', same, [])
        self.assertEqual((v, good), ('INFO', True), detail)
        self.assertTrue(detail.startswith('premise not met: '), detail)
        self.assertNotIn('DIFFERS', detail)
        # the other controls of the recording are judged as before
        lines = cdc.control_lines(self.got(same), 'rewind', [])
        self.assertEqual([x[0] for x in lines], [f'ctl_{c}' for c in cdc.CONTROLS])
        self.assertTrue(all(x[3] for x in lines), lines)

    def test_premise_met_and_same_still_differs(self):
        """The plant: a rule that gives the design's cuts where a cut repeats
        a group is not hidden by the premise (the guard dropped, or keyed on
        the table alone, reads this INFO)."""
        key, v, detail, good = self.line('rewind', ('same', "the rule txg-alone gives the design's 32 cuts here"),
                                         [(29, 51)])
        self.assertEqual((v, good), ('SAME', False), detail)
        self.assertIn('premise met: cut 29 (group 51)', detail)
        self.assertIn('DIFFERS', detail)
        key, v, detail, good = self.line('rewindf', ('same', 'x'), [(3, 9)])
        self.assertEqual((v, good), ('SAME', False), detail)

    def test_premise_met_and_caught(self):
        key, v, detail, good = self.line('rewind', ('caught', 'cut 29: the daemon\'s is group 51'), [(29, 51)])
        self.assertEqual((v, good), ('CAUGHT', True), detail)
        self.assertIn('premise met', detail)
        self.assertNotIn('DIFFERS', detail)

    def test_only_same_where_caught_is_wanted(self):
        # a missed rule is a verdict whatever the premise
        key, v, detail, good = self.line('rewind', ('missed', 'x'), [])
        self.assertEqual((v, good), ('MISSED', False), detail)
        # where the table takes same, same is as before, with no premise words
        for name, want in (('life', 'same'), ('multihost', 'same or caught')):
            key, v, detail, good = self.line(name, ('same', 'x'), [])
            self.assertEqual((v, good, detail), ('SAME', True, f'x (expected: {want})'))
        # a caught rule on a recording whose table wants same still differs
        key, v, detail, good = self.line('life', ('caught', 'x'), [(1, 2)])
        self.assertEqual((v, good), ('CAUGHT', False), detail)


class HeldFixture(unittest.TestCase):
    """The images a right daemon would leave on the fixture life."""

    def setUp(self):
        records, read, dev = fixture('life')
        cs, at = daemon_cuts_of(records, read, dev)
        op = cut_ref.opens(records, read, dev, cs)
        text, marks = request_log(records, read, dev, at, hashes=True)
        self.recs, self.dcuts = cdc.records_of(cdc.parse_log(text)[0]['lines'], cdc.read_marks(marks))
        self.written, self.blocks, self.final = held_images(records, cs, op)

    def wrong_in_mid(self, k=1, value='0' * 16):
        """The maps with the first k blocks of the middle written cut's
        map held wrong -> (maps, the blocks made wrong)."""
        mid = self.written[len(self.written) // 2]['number']
        blocks = {n: dict(m) for n, m in self.blocks.items()}
        bad = sorted(blocks[mid])[:k]
        for b in bad:
            blocks[mid][b] = value
        return blocks, bad

    def judge(self, written=None, blocks=None, final=None):
        return cdc.held_content(self.recs, self.dcuts, written or self.written, blocks or self.blocks,
                                self.final if final is None else final)


class HeldContent(HeldFixture):
    """The second stage: the content of each held cut the holder wrote,
    against the reference's at the cut's instant."""

    def test_a_right_daemon(self):
        ok, detail, controls, _ = self.judge()
        self.assertTrue(ok, detail)
        self.assertIn(f'{len(self.written)} of {len(self.dcuts)} cuts written', detail)
        self.assertEqual({c: v for c, (v, _) in controls.items()}, cdc.CONTENT_EXPECTED)

    def test_some_cuts_written(self):
        """Cuts let go or replaced while waiting are never written: the next
        written cut's map holds their blocks."""
        keep = [w for k, w in enumerate(self.written) if k % 3 == 2 or k == len(self.written) - 1]
        blocks, acc = {}, {}
        for w in self.written:
            acc.update(self.blocks[w['number']])
            if w in keep:
                blocks[w['number']], acc = acc, {}
        ok, detail, _, _ = self.judge(keep, blocks)
        self.assertTrue(ok, detail)

    def test_a_block_held_wrong(self):
        mid = self.written[len(self.written) // 2]['number']
        blocks = {n: dict(m) for n, m in self.blocks.items()}
        b = sorted(blocks[mid])[0]
        blocks[mid][b] = '0' * 16
        ok, detail, _, _ = self.judge(blocks=blocks)
        self.assertIs(ok, False)
        self.assertIn(f'cut {mid}', detail)
        self.assertIn(f'block {b}: ', detail)
        self.assertIn(f"{'0' * 16} held", detail)

    def test_a_block_left_out_of_a_map(self):
        mid = self.written[len(self.written) // 2]['number']
        blocks = {n: dict(m) for n, m in self.blocks.items()}
        del blocks[mid][sorted(blocks[mid])[-1]]
        self.assertFalse(self.judge(blocks=blocks)[0])

    def test_the_held_group_differs_from_the_cut_line(self):
        written = [dict(w) for w in self.written]
        written[1]['group'] += 1
        ok, detail = self.judge(written)[:2]
        self.assertIs(ok, False)
        self.assertIn('its cut line says', detail)

    def test_the_held_answer_differs_from_the_cut_line(self):
        written = [dict(w) for w in self.written]
        written[1]['opens'] = 'rewind' if written[1]['opens'] == 'itself' else 'itself'
        ok, detail = self.judge(written)[:2]
        self.assertIs(ok, False)
        self.assertIn('its cut line says', detail)

    def test_a_block_written_and_in_no_map(self):
        """A block the reference wrote that no map held and the image does
        not hold (the review of #103, S2): zeros held, its write wanted."""
        once = {}
        for n, m in self.blocks.items():
            for b in m:
                once[b] = once.get(b, 0) + 1
        n, b = next((n, b) for n, m in self.blocks.items() for b in sorted(m) if once[b] == 1)
        blocks = {k: dict(m) for k, m in self.blocks.items()}
        del blocks[n][b]
        final = dict(self.final)
        del final[b]
        ok, detail = self.judge(blocks=blocks, final=final)[:2]
        self.assertIs(ok, False)
        self.assertIn(f'block {b}: ', detail)

    def test_a_block_never_written_held_in_a_map(self):
        """Content the daemon put, inside a map, in a block no write
        touched (the review of #103, S2)."""
        mid = self.written[len(self.written) // 2]['number']
        blocks = {k: dict(m) for k, m in self.blocks.items()}
        blocks[mid][10 ** 5] = 'f' * 16
        final = dict(self.final)
        final[10 ** 5] = 'f' * 16
        ok, detail = self.judge(blocks=blocks, final=final)[:2]
        self.assertIs(ok, False)
        self.assertIn(f'block {10 ** 5}: {cdc.ZERO} wanted', detail)

    def test_the_last_cut_not_written(self):
        final = {}
        for w in self.written[:-1]:
            final.update(self.blocks[w['number']])
        final = {b: h for b, h in final.items() if h != cdc.ZERO}
        ok, detail = self.judge(self.written[:-1], final=final)[:2]
        self.assertIs(ok, False)
        self.assertIn('the last cut written', detail)
        self.assertNotIn('after the drain', detail)

    def test_a_block_outside_every_map(self):
        final = dict(self.final)
        final[10 ** 5] = 'f' * 16
        ok, detail = self.judge(final=final)[:2]
        self.assertIs(ok, False)
        self.assertIn('differ from what the maps wrote', detail)

    def test_no_cut_written(self):
        with self.assertRaises(RigError):
            cdc.held_content(self.recs, self.dcuts, [], {})

    def test_a_discarded_block_reads_either(self):
        """A block discarded after a write: its old content or zeros (the
        lead, M2.T3); a block a write covers in part is not known."""
        a = 'a' * 16
        text = (f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n'
                f'2\t{PID}\trecv\t3\twrite\t16\t8\t-\n3\t{PID}\tapplied\t3\twrite\t-\t-\t-\t{a}\n'
                f'4\t{PID}\trecv\t4\twrite\t81\t2\t-\n5\t{PID}\tapplied\t4\twrite\t-\t-\t-\t-\n'
                f'6\t{PID}\trecv\t1\tflush\t0\t0\t-\n7\t{PID}\tbarrier\t1\tflush\t-\t-\t-\n'
                f'8\t{PID}\tcut\t1\tflush\titself\t1\t5\n'
                f'9\t{PID}\trecv\t2\tdiscard\t16\t8\t-\n'
                f'10\t{PID}\trecv\t1\tflush\t0\t0\t-\n11\t{PID}\tbarrier\t1\tflush\t-\t-\t-\n'
                f'12\t{PID}\tcut\t1\tflush\titself\t2\t6\n')
        recs, dcuts = cdc.records_of(cdc.parse_log(text)[0]['lines'], [])
        written = [{'number': 1, 'group': 5, 'opens': 'itself', 'blocks': 2},
                   {'number': 2, 'group': 6, 'opens': 'itself', 'blocks': 1}]
        for held, want in ((a, True), (cdc.ZERO, True), ('b' * 16, False)):
            blocks = {1: {2: a, 10: 'c' * 16}, 2: {2: held}}
            ok, detail, _, _ = cdc.held_content(recs, dcuts, written, blocks)
            self.assertEqual(ok, want, (held, detail))
        ok, detail, _, _ = cdc.held_content(recs, dcuts, written, {1: {2: a, 10: 'c' * 16}, 2: {2: a}})
        self.assertIn('1 of them discarded', detail)
        self.assertIn('not known to the reference', detail)

    def test_the_blocks_held_wrong_are_named(self):
        mid = self.written[len(self.written) // 2]['number']
        blocks = {n: dict(m) for n, m in self.blocks.items()}
        b = sorted(blocks[mid])[0]
        blocks[mid][b] = '0' * 16
        self.assertIn(b, self.judge(blocks=blocks)[3])
        self.assertEqual(self.judge()[3], set())

    def test_a_write_zeroes_with_an_overlapping_write_in_the_store(self):
        """Only the blocks a write-zeroes shares with a write received
        before it and not applied yet are not placed for certain."""
        text = (f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n'
                f'2\t{PID}\trecv\t3\twrite\t8\t16\t-\n'
                f'3\t{PID}\trecv\t4\twrite_zeroes\t16\t16\t-\n'
                f'4\t{PID}\tapplied\t3\twrite\t-\t-\t-\t{"a" * 16},{"b" * 16}\n'
                f'5\t{PID}\trecv\t5\twrite_zeroes\t64\t8\t-\n')
        recs, _ = cdc.records_of(cdc.parse_log(text)[0]['lines'], [])
        wz = [r for r in recs if r.get('op') == 'write_zeroes']
        self.assertEqual([r['ambiguous'] for r in wz], [{2}, set()])

    def test_the_unplaced_blocks_of_each_cut(self):
        """Codex on #103: ambiguity is the cuts' after the write-zeroes,
        ends where a write received after it sets the block again, and a
        definite wrong block beside it stays a verdict."""
        b, c = 'b' * 16, 'c' * 16
        recs, dcuts = unplaced_log()
        right = {1: {1: cdc.ZERO, 2: b}, 2: {3: c}}
        ok, detail, _, wrong = cdc.held_content(recs, dcuts, UNPLACED_WRITTEN, right, {2: b, 3: c})
        self.assertIsNone(ok, detail)
        self.assertEqual(wrong, {1})
        # another block wrong too: a verdict
        ok, detail, _, _ = cdc.held_content(recs, dcuts, UNPLACED_WRITTEN, {1: {1: cdc.ZERO, 2: c}, 2: {3: c}},
                                            {2: c, 3: c})
        self.assertIs(ok, False, detail)
        # block 1 set again by a write received after the write-zeroes:
        # cut 2 must hold it, and zeros there are a verdict
        recs, dcuts = unplaced_log(rewrite=True)
        ok, detail, _, _ = cdc.held_content(recs, dcuts, UNPLACED_WRITTEN, right, {2: b, 3: c})
        self.assertIs(ok, False, detail)
        self.assertIn('cut 2', detail)
        ok, detail, _, _ = cdc.held_content(recs, dcuts, UNPLACED_WRITTEN,
                                            {1: {1: cdc.ZERO, 2: b}, 2: {1: 'd' * 16, 3: c}},
                                            {1: 'd' * 16, 2: b, 3: c})
        self.assertIsNone(ok, detail)
        self.assertIn('cut 1', detail)
        # block 1 zeroed again by a write-zeroes received after the first,
        # with no write pending: cut 2 must hold zeros there (Codex on
        # #103, at a37b914)
        recs, dcuts = unplaced_log(rezero=True)
        ok, detail, _, _ = cdc.held_content(recs, dcuts, UNPLACED_WRITTEN,
                                            {1: {1: cdc.ZERO, 2: b}, 2: {1: 'a' * 16, 3: c}},
                                            {1: 'a' * 16, 2: b, 3: c})
        self.assertIs(ok, False, detail)
        self.assertIn('cut 2', detail)
        # zeros there: only cut 1's unplaced block is left
        ok, detail, _, wrong = cdc.held_content(recs, dcuts, UNPLACED_WRITTEN, {1: {1: cdc.ZERO, 2: b}, 2: {3: c}},
                                                {2: b, 3: c})
        self.assertIsNone(ok, detail)
        self.assertNotIn('cut 2', detail)
        self.assertEqual(wrong, {1})

    def test_write_zeroes_read_as_zeros(self):
        model = {}
        cdc.apply(model, {'flags': ['discard'], 'op': 'write_zeroes', 'offset': 4096, 'bytes': 8192 + 512})
        self.assertEqual(model, {1: cdc.ZERO, 2: cdc.ZERO, 3: None})

    def test_a_block_discarded_in_part_is_not_known(self):
        model = {1: 'a' * 16, 3: 'c' * 16}
        cdc.apply(model, {'flags': ['trim'], 'offset': 4096, 'bytes': 8192 + 512})
        self.assertEqual(model, {1: frozenset({'a' * 16, cdc.ZERO}), 2: frozenset({cdc.ZERO}), 3: None})

    def zeroes_behind(self, order):
        """A write of block 10 (a) applied; a write of block 30 (b)
        received; then ORDER's requests received, of `flush` (tag 3, the
        cut's), `flush2` (tag 5) and `zeroes` (block 10); then b applied,
        the barriers in the order received, and cut 1 at flush 3's. The
        review of #103's D1, from its reproducer -> (records, cuts)."""
        a, b = 'a' * 16, 'b' * 16
        out = [f'1\t{PID}\tstart\t0\t-\t-\t-\t64', f'2\t{PID}\tcuts\t-\t-\t-\t-\tbegun',
               f'3\t{PID}\trecv\t1\twrite\t80\t8\t-', f'4\t{PID}\tapplied\t1\twrite\t-\t-\t-\t{a}',
               f'5\t{PID}\trecv\t2\twrite\t240\t8\t-']
        ns = 6
        what = {'flush': ('3', 'flush', '18446744073709551615', '0'), 'flush2': ('5', 'flush', '0', '0'),
                'zeroes': ('4', 'write_zeroes', '80', '8'), 'discard': ('6', 'discard', '80', '8')}
        for x in order:
            tag, op, sec, n = what[x]
            out.append(f'{ns}\t{PID}\trecv\t{tag}\t{op}\t{sec}\t{n}\t-')
            ns += 1
        out.append(f'{ns}\t{PID}\tapplied\t2\twrite\t-\t-\t-\t{b}')
        for x in order:
            if x.startswith('flush'):
                tag = what[x][0]
                out.append(f'{ns + 1}\t{PID}\tbarrier\t{tag}\tflush\t-\t-\t-')
                if tag == '3':
                    out.append(f'{ns + 2}\t{PID}\tcut\t3\tflush\titself\t1\t5')
                ns += 2
        return cdc.records_of(cdc.parse_log('\n'.join(out) + '\n')[0]['lines'], [])

    @staticmethod
    def kinds(recs):
        return [r.get('op') if r.get('op') == 'write_zeroes' else 'trim' if 'trim' in r['flags']
                else f"barrier {r['tag']}" if 'flush' in r['flags'] else f"receipt {r['tag']}"
                if 'receipt' in r['flags'] else f"write {r['tag']}" for r in recs]

    def test_a_write_zeroes_received_while_a_flush_waits(self):
        """A write-zeroes received after a flush takes effect after its
        barrier (the store accepts in the order received): the cut holds
        the block as it was (the review of #103, D1)."""
        a, b = 'a' * 16, 'b' * 16
        written = [{'number': 1, 'group': 5, 'opens': 'itself', 'blocks': 2}]
        recs, dcuts = self.zeroes_behind(['flush', 'zeroes'])
        self.assertEqual(self.kinds(recs), ['write 1', 'receipt 3', 'write 2', 'barrier 3', 'write_zeroes'])
        ok, detail, _, wrong = cdc.held_content(recs, dcuts, written, {1: {10: a, 30: b}}, {10: a, 30: b})
        self.assertTrue(ok, detail)
        # The same write-zeroes received before the flush is in the cut.
        recs, dcuts = self.zeroes_behind(['zeroes', 'flush'])
        self.assertEqual(self.kinds(recs), ['write 1', 'write_zeroes', 'receipt 3', 'write 2', 'barrier 3'])
        ok, detail, _, wrong = cdc.held_content(recs, dcuts, written, {1: {10: a, 30: b}}, {10: a, 30: b})
        self.assertFalse(ok)
        self.assertEqual(wrong, {10})
        ok, detail, _, _ = cdc.held_content(recs, dcuts, written, {1: {10: cdc.ZERO, 30: b}}, {30: b})
        self.assertTrue(ok, detail)

    def test_behind_the_last_flush_received_before_it(self):
        recs, _ = self.zeroes_behind(['flush', 'zeroes', 'flush2'])
        self.assertEqual(self.kinds(recs), ['write 1', 'receipt 3', 'receipt 5', 'write 2', 'barrier 3',
                                            'write_zeroes', 'barrier 5'])
        recs, _ = self.zeroes_behind(['flush', 'flush2', 'zeroes', 'discard'])
        self.assertEqual(self.kinds(recs), ['write 1', 'receipt 3', 'receipt 5', 'write 2', 'barrier 3',
                                            'barrier 5', 'write_zeroes', 'trim'])

    def test_hashes_must_cover_the_write(self):
        text = (f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n2\t{PID}\trecv\t3\twrite\t16\t16\t-\n'
                f'3\t{PID}\tapplied\t3\twrite\t-\t-\t-\t{"a" * 16}\n')
        with self.assertRaises(RigError):
            cdc.records_of(cdc.parse_log(text)[0]['lines'], [])


class HeldLines(HeldFixture):
    """held_lines on a recording's directory written from the fixture: the
    holder's files, the status, what it was given."""

    def lines(self, name='life', status=None, final=None, log='', status_held=None, cuts_line='begun',
              recs=None, dcuts=None, written=None, blocks=None, image=None, begun=None, starts=None,
              bound_held=None, before=None):
        import shutil
        import tempfile
        d = tempfile.mkdtemp(prefix='cdc-held-')
        try:
            holder_files(d, written or self.written, blocks or self.blocks, self.final if image is None else image,
                         log=log or '1\t> t1 held\n',
                         held_final=final if final is not None else '9 9 uploading itself 3\n',
                         status_held=status_held if status_held is not None else 'cuts_held 1\n',
                         starts=starts or ({'bound': FILLED_START, 'boundsparse': SPARSE_START}.get(name, START_STATUS),),
                         bound_held={'bound': FILLED_HELD, 'boundsparse': SPARSE_HELD}.get(name)
                         if bound_held is None else bound_held, before=before)
            inst = {'lines': [{'event': 'cuts', 'result': cuts_line}]}
            got = []
            rc = cdc.held_lines(lambda k, v, t: got.append((k, v, t)), d, [inst] * len(begun or [1]), recs or self.recs,
                                dcuts or self.dcuts, status or {'cut_state': 'begun', 'cuts_abandoned': '0'},
                                512 << 20, name, begun)
            return rc, {k: (v, t) for k, v, t in got}
        finally:
            shutil.rmtree(d)

    def test_a_right_daemon(self):
        rc, lines = self.lines()
        self.assertEqual(rc, (0, False), lines)
        for k in ('cut_state', 'cuts_held', 'held_content'):
            self.assertEqual(lines[k][0], 'PASS', (k, lines[k]))
        self.assertEqual(lines['cuts_abandoned'][0], 'INFO')

    def test_a_floor_not_met_is_the_rigs_error(self):
        """Either floor's ERROR is returned as the rig's (the review of
        #115, G3: plants H10 and A6), and leaves the verdict alone: a right
        daemon's held cuts with no cut held across a start (takeover) or
        no state begun again (a start that acknowledged a failure)."""
        rc, lines = self.lines(name='takeover')
        self.assertEqual(lines['held_across_start'][0], 'ERROR', lines['held_across_start'])
        self.assertEqual(rc, (0, True), {k: v for k, v in lines.items() if v[0] in ('FAIL', 'ERROR')})
        rc, lines = self.lines(begun=[True, True])
        self.assertEqual(lines['carried_across_failure'], ('ERROR', 'no cut of the new state was written'))
        self.assertEqual(rc, (0, True), {k: v for k, v in lines.items() if v[0] in ('FAIL', 'ERROR')})
        # a cut written across the start with no block from a copy is under
        # the floor too, and only one with blocks is named (G2: plant H8)
        from unittest import mock
        with mock.patch.object(cdc, 'held_across_start', lambda *a: [(9, 1, 2, 0)]):
            rc, lines = self.lines(name='takeover')
        self.assertEqual((rc, lines['held_across_start'][0]), ((0, True), 'ERROR'))
        with mock.patch.object(cdc, 'held_across_start', lambda *a: [(9, 1, 2, 0), (10, 1, 2, 4)]):
            rc, lines = self.lines(name='takeover')
        self.assertEqual((rc, lines['held_across_start']), ((0, False), (
            'INFO', 'cut 10, counted by instance 1 and written by instance 2: 4 blocks from copies instance 1 made')))
        # and neither is asked where its recording is not
        rc, lines = self.lines()
        self.assertEqual(rc, (0, False))
        self.assertNotIn('held_across_start', lines)
        self.assertNotIn('carried_across_failure', lines)

    def test_the_start_rule_at_the_take_over_is_the_precondition_not_reached(self):
        """takeover: when the take-over's start fired M4.2's start rule and
        abandoned the held cuts (status-start-2.txt), no cut can be held
        across it. held_across_start stays the rig's ERROR (exit 2, never
        INFO), and says the precondition was not reached and why, naming
        the rule (#313's run 49802595017 on arm64: cuts_held 2,
        cuts_abandoned 2, discard_start_whole 1 at start 2)."""
        fired = START_STATUS + 'cuts_held 2\ncuts_abandoned 2\ndiscard_start_whole 1\n'
        rc, lines = self.lines(name='takeover', starts=(START_STATUS, fired))
        v, t = lines['held_across_start']
        self.assertEqual((rc, v), ((0, True), 'ERROR'), t)
        self.assertIn('precondition not reached: the start rule (M4.2, discard_start_whole 1) abandoned the held '
                      'cuts', t)
        self.assertIn('cuts_abandoned 2', t)
        self.assertNotIn('cuts were abandoned', t)
        # cuts_abandoned risen across the kill with no start-whole counted:
        # the precondition, naming the counter that moved and not the rule
        # (the review of #317: "discard_start_whole 0 abandoned" says a
        # rule fired whose own counter says it did not)
        # cuts_abandoned counts since the state began (status.rs), so it
        # says the take-over abandoned a cut only against the rig's sample
        # just before the kill (status-take-over-before.txt)
        rose = START_STATUS + 'cuts_held 0\ncuts_abandoned 2\ndiscard_start_whole 0\n'
        before = START_STATUS + 'cuts_held 2\ncuts_abandoned 0\n'
        rc, lines = self.lines(name='takeover', starts=(START_STATUS, rose), before=before)
        v, t = lines['held_across_start']
        self.assertEqual((rc, v), ((0, True), 'ERROR'), t)
        self.assertIn('precondition not reached: cuts were abandoned at the take-over (cuts_abandoned 0 before the '
                      "kill, 2 at start 2) with the start rule's own counter at 0", t)
        self.assertNotIn('the start rule (M4.2', t)
        self.assertNotIn('abandoned the held cuts', t)
        # a rise with a cut still held (Codex on #320: the bound can drop
        # the oldest held cut and pass its map on, state.rs::abandon): the
        # delta and what is missing, not "no cut could be held across it"
        part = START_STATUS + 'cuts_held 1\ncuts_abandoned 2\ndiscard_start_whole 0\n'
        rc, lines = self.lines(name='takeover', starts=(START_STATUS, part),
                               before=START_STATUS + 'cuts_held 2\ncuts_abandoned 1\n')
        v, t = lines['held_across_start']
        self.assertEqual((rc, v), ((0, True), 'ERROR'), t)
        self.assertNotIn('precondition', t)
        self.assertNotIn('no cut could be held', t)
        self.assertIn('the recording is there to show copies surviving a start', t)
        self.assertIn("cuts_abandoned rose from 1 before the kill to 2 at start 2 (1 abandoned at the take-over, "
                      "the start rule's own counter at 0) and cuts_held is 1 there: a cut may have been held across "
                      "it, and none was written with a block from an earlier instance's copy", t)
        # the same count before and after the kill (Codex on #320: 2 and 2,
        # discard_start_whole 0, cuts_held 1): the counters, and no cause
        same = START_STATUS + 'cuts_held 1\ncuts_abandoned 2\ndiscard_start_whole 0\n'
        for b, seen in ((START_STATUS + 'cuts_held 2\ncuts_abandoned 2\n', 'cuts_abandoned 2 before the kill'),
                        (None, 'no status before the kill to compare with')):
            rc, lines = self.lines(name='takeover', starts=(START_STATUS, same), before=b)
            v, t = lines['held_across_start']
            self.assertEqual((rc, v), ((0, True), 'ERROR'), t)
            self.assertNotIn('precondition', t)
            self.assertNotIn('were abandoned', t)
            self.assertIn('the recording is there to show copies surviving a start', t)
            self.assertIn("status-start-2.txt: cuts_held '1', cuts_abandoned 2, discard_start_whole 0", t)
            self.assertIn(f'{seen}: no cause inferred', t)
        # the rule counted with no cut abandoned (none was held then): the rule's words
        alone = START_STATUS + 'cuts_held 0\ncuts_abandoned 0\ndiscard_start_whole 1\n'
        rc, lines = self.lines(name='takeover', starts=(START_STATUS, alone))
        self.assertIn('precondition not reached: the start rule (M4.2, discard_start_whole 1) abandoned the held '
                      'cuts', lines['held_across_start'][1])
        self.assertNotIn('cuts were abandoned', lines['held_across_start'][1])
        # a start that abandoned nothing keeps the floor's own words
        calm = START_STATUS + 'cuts_held 2\ncuts_abandoned 0\ndiscard_start_whole 0\n'
        rc, lines = self.lines(name='takeover', starts=(START_STATUS, calm))
        v, t = lines['held_across_start']
        self.assertEqual((rc, v), ((0, True), 'ERROR'), t)
        self.assertNotIn('precondition', t)
        self.assertIn('the recording is there to show copies surviving a start', t)
        # the third start's own abandonment ((b) kills with a mark held) is not the take-over's
        rc, lines = self.lines(name='takeover', starts=(START_STATUS, calm, fired))
        self.assertNotIn('precondition', lines['held_across_start'][1])

    def test_a_missing_cuts_held_is_not_read_as_0(self):
        """A rise in cuts_abandoned with no cuts_held at start 2 is missing
        evidence, not "none is held": the words give it as not said and
        infer no precondition (the review of #320: the plant `held in ('0',
        '')` survived every test). The line stays the rig's ERROR."""
        rose = START_STATUS + 'cuts_abandoned 2\ndiscard_start_whole 0\n'
        before = START_STATUS + 'cuts_held 2\ncuts_abandoned 0\n'
        rc, lines = self.lines(name='takeover', starts=(START_STATUS, rose), before=before)
        v, t = lines['held_across_start']
        self.assertEqual((rc, v), ((0, True), 'ERROR'), t)
        self.assertNotIn('precondition', t)
        self.assertNotIn('none is held at start 2', t)
        self.assertNotIn('no cut could be held', t)
        self.assertIn("status-start-2.txt: cuts_held None", t)
        self.assertIn('cuts_held is not said there: a cut may have been held across it', t)
        # and an empty value is not 0 either
        rc, lines = self.lines(name='takeover', starts=(START_STATUS, START_STATUS + 'cuts_held \ncuts_abandoned 2\n'
                                                        'discard_start_whole 0\n'), before=before)
        v, t = lines['held_across_start']
        self.assertEqual((rc, v), ((0, True), 'ERROR'), t)
        self.assertNotIn('precondition', t)

    def test_a_cut_held_across_the_take_over_stays_info_whatever_start_2_says(self):
        from unittest import mock
        fired = START_STATUS + 'cuts_held 2\ncuts_abandoned 2\ndiscard_start_whole 1\n'
        calm = START_STATUS + 'cuts_held 2\ncuts_abandoned 0\ndiscard_start_whole 0\n'
        for start2 in (calm, fired):
            with mock.patch.object(cdc, 'held_across_start', lambda *a: [(9, 1, 2, 3)]):
                rc, lines = self.lines(name='takeover', starts=(START_STATUS, start2))
            self.assertEqual((rc, lines['held_across_start']), ((0, False), (
                'INFO', 'cut 9, counted by instance 1 and written by instance 2: 3 blocks from copies instance 1 '
                'made')))

    def test_a_held_cut_the_daemon_could_not_read(self):
        """The holder's VERDICT (cut_hold.py: a refused read of a cut still
        being uploaded) is a FAIL line, not the rig's error, and nothing
        after it is judged (the holder ended there)."""
        rc, lines = self.lines(log='1\t> t1 held\n2\tVERDICT cut 9 is still being uploaded after its write was '
                               'refused (refused: read block 7 of cut 9: Input/output error (os error 5))\n')
        self.assertEqual(rc, (1, False))
        self.assertEqual(lines['held_reads'][0], 'FAIL')
        self.assertIn('read block 7 of cut 9', lines['held_reads'][1])
        self.assertNotIn('held_content', lines)
        self.assertEqual(self.lines()[1]['held_reads'][0], 'PASS')

    def test_the_state_not_begun(self):
        self.assertEqual(self.lines(cuts_line='taken_up')[1]['cut_state'][0], 'FAIL')
        rc, lines = self.lines(status={'cut_state': 'off', 'cuts_abandoned': '0'})
        self.assertEqual((rc[0], lines['cut_state'][0]), (1, 'FAIL'))

    def test_cuts_held_not_the_list(self):
        rc, lines = self.lines(status_held='cuts_held 2\n')
        self.assertEqual((rc[0], lines['cuts_held'][0]), (1, 'FAIL'))

    def test_bound_must_abandon(self):
        rc, lines = self.lines(name='bound')
        self.assertEqual((rc[0], lines['cuts_abandoned'][0]), (1, 'FAIL'))
        rc, lines = self.lines(name='bound', status={'cut_state': 'begun', 'cuts_abandoned': '2'})
        self.assertEqual((rc[0], lines['cuts_abandoned'][0]), (0, 'PASS'))

    def test_boundsparse_must_abandon_none(self):
        """M2.4e: on a sparse volume a daemon that keeps the image's holes
        copies no write into one, so the copies stay under the bound and
        no cut is abandoned. The status is the one the rig reads, after
        the holder let every cut go (44378510338): holes dropped with
        their count, copies 0. A daemon before status version 17 is asked
        nothing; one at 17 without cut_holes is the rig's error."""
        def st(**kw):
            return {'cut_state': 'begun', 'status_version': '17', 'cuts_abandoned': '0', 'cut_copied_bytes': '0',
                    'cut_bound_bytes': '268435456', 'cut_holes': 'dropped', 'cut_hole_chunks': '8192', **kw}
        rc, lines = self.lines(name='boundsparse', status=st())
        self.assertEqual((rc[0], lines['cuts_abandoned'][0]), (0, 'PASS'))
        self.assertIn('the copies stayed under the bound', lines['cuts_abandoned'][1])
        self.assertNotIn('nothing copied', lines['cuts_abandoned'][1])
        rc, lines = self.lines(name='boundsparse', status=st(cuts_abandoned='1'))
        self.assertEqual((rc[0], lines['cuts_abandoned'][0]), (1, 'FAIL'))
        rc, lines = self.lines(name='boundsparse', status=st(cuts_abandoned=''))
        self.assertEqual((rc[0], lines['cuts_abandoned'][0]), (1, 'FAIL'))
        # a daemon of version 17 that took no holes: judged, and says so
        rc, lines = self.lines(name='boundsparse', status=st(cut_holes='none', cut_hole_chunks='0', cuts_abandoned='2'))
        self.assertEqual((rc[0], lines['cuts_abandoned'][0]), (1, 'FAIL'))
        self.assertIn('took no holes', lines['cuts_abandoned'][1])
        rc, lines = self.lines(name='boundsparse', status=st(cut_holes='none', cut_hole_chunks='0'))
        self.assertEqual((rc[0], lines['cuts_abandoned'][0]), (0, 'PASS'))
        # a later version is judged too
        rc, lines = self.lines(name='boundsparse', status=st(status_version='18', cuts_abandoned='1'))
        self.assertEqual((rc[0], lines['cuts_abandoned'][0]), (1, 'FAIL'))
        # version 17 without the key: the rig cannot tell
        no_key = st(cuts_abandoned='1')
        del no_key['cut_holes'], no_key['cut_hole_chunks']
        rc, lines = self.lines(name='boundsparse', status=no_key)
        self.assertEqual(lines['cuts_abandoned'][0], 'ERROR')
        # before 17: asked nothing, with or without the key
        for older in (st(status_version='16', cuts_abandoned='3'), st(status_version='', cuts_abandoned='3')):
            rc, lines = self.lines(name='boundsparse', status=older)
            self.assertEqual((rc[0], lines['cuts_abandoned'][0]), (0, 'INFO'))
            self.assertIn('keeps no holes', lines['cuts_abandoned'][1])
        # bound itself: as before, on its zero-filled volume
        rc, lines = self.lines(name='bound', status=st())
        self.assertEqual((rc[0], lines['cuts_abandoned'][0]), (1, 'FAIL'))

    def bound_st(self, **kw):
        return {'cut_state': 'begun', 'status_version': '17', 'cuts_abandoned': '0', 'cut_copied_bytes': '0',
                'cut_bound_bytes': '268435456', 'cut_holes': 'dropped', 'cut_hole_chunks': '8192', **kw}

    def test_boundsparse_judges_the_copies_while_the_first_cut_is_held(self):
        """The copies are read while the cut that made them is held
        (status-bound-held.txt), not after the let-go, when they are 0 for
        any daemon (review of #123, F4): a cut held, its holes held, none
        abandoned, and under 4 MiB."""
        rc, lines = self.lines(name='boundsparse', status=self.bound_st())
        self.assertEqual(rc, (0, False), lines)
        self.assertEqual(lines['cut_copied_held'][0], 'PASS')
        self.assertIn("cut_copied_bytes '917504'", lines['cut_copied_held'][1])
        held = dict(ln.split(' ', 1) for ln in SPARSE_HELD.splitlines())

        def with_held(**kw):
            return ''.join(f'{k} {v}\n' for k, v in {**held, **kw}.items())
        # 4 MiB is the limit, not under it; a daemon that copied the writes
        # into holes holds about 320 MiB
        for bad in (dict(cut_copied_bytes=str(4 << 20)), dict(cut_copied_bytes=str(320 << 20)),
                    dict(cuts_held='0'), dict(cuts_abandoned='1'), dict(cut_holes='dropped'),
                    dict(cut_holes='none')):
            rc, lines = self.lines(name='boundsparse', status=self.bound_st(), bound_held=with_held(**bad))
            self.assertEqual((rc[0], lines['cut_copied_held'][0]), (1, 'FAIL'), bad)
        rc, lines = self.lines(name='boundsparse', status=self.bound_st(),
                               bound_held=with_held(cut_copied_bytes=str((4 << 20) - 1)))
        self.assertEqual((rc[0], lines['cut_copied_held'][0]), (0, 'PASS'))
        # figures that cannot be read: the rig's error, not a verdict
        for bad in (dict(cut_copied_bytes=''), dict(cuts_held='x'), dict(cuts_abandoned='')):
            rc, lines = self.lines(name='boundsparse', status=self.bound_st(), bound_held=with_held(**bad))
            self.assertEqual((rc, lines['cut_copied_held'][0]), ((0, True), 'ERROR'), bad)
        # a reading without the hole set or the abandoned count cannot show the property (review of #130, S3)
        for gone in ('cut_holes', 'cuts_abandoned'):
            rc, lines = self.lines(name='boundsparse', status=self.bound_st(),
                                   bound_held=''.join(f'{k} {v}\n' for k, v in held.items() if k != gone))
            self.assertEqual((rc, lines['cut_copied_held'][0]), ((0, True), 'ERROR'), gone)
        rc, lines = self.lines(name='boundsparse', status=self.bound_st(), bound_held='cuts_held 1\n')
        self.assertEqual((rc, lines['cut_copied_held'][0]), ((0, True), 'ERROR'))
        rc, lines = self.lines(name='boundsparse', status=self.bound_st(), bound_held='')
        self.assertEqual((rc, lines['cut_copied_held'][0]), ((0, True), 'ERROR'))
        # no such read at version 17: the recording did not get as far
        import shutil
        import tempfile
        d = tempfile.mkdtemp(prefix='cdc-bound-')
        try:
            with open(os.path.join(d, 'status-start-1.txt'), 'w') as f:
                f.write(SPARSE_START)
            with self.assertRaises(RigError):
                cdc.bound_lines(lambda *a: None, d, 'boundsparse', 0, False)
        finally:
            shutil.rmtree(d)

    def test_the_premise_of_bound_and_boundsparse(self):
        """The status once the first start was ready: bound's volume,
        written through at its create, has no hole chunk; boundsparse's
        holds its holes, and some."""
        rc, lines = self.lines(name='bound', status=self.bound_st(cuts_abandoned='1'))
        self.assertEqual(rc, (0, False), lines)
        self.assertEqual(lines['bound_premise'][0], 'PASS')
        self.assertEqual(lines['cut_copied_held'][0], 'INFO')
        self.assertIn("cuts_abandoned '1'", lines['cut_copied_held'][1])
        rc, lines = self.lines(name='bound', status=self.bound_st(cuts_abandoned='1'), starts=(SPARSE_START,))
        self.assertEqual((rc[0], lines['bound_premise'][0]), (1, 'FAIL'))
        rc, lines = self.lines(name='bound', status=self.bound_st(cuts_abandoned='1'),
                               starts=(START_STATUS + 'cut_holes held\ncut_hole_chunks 1\n',))
        self.assertEqual((rc[0], lines['bound_premise'][0]), (1, 'FAIL'))
        rc, lines = self.lines(name='boundsparse', status=self.bound_st())
        self.assertEqual(lines['bound_premise'][0], 'PASS')
        for start in (FILLED_START, START_STATUS + 'cut_holes none\ncut_hole_chunks 0\n',
                      START_STATUS + 'cut_holes dropped\ncut_hole_chunks 8192\n'):
            rc, lines = self.lines(name='boundsparse', status=self.bound_st(), starts=(start,))
            self.assertEqual((rc[0], lines['bound_premise'][0]), (1, 'FAIL'), start)
        for start in (START_STATUS, START_STATUS + 'cut_holes held\n', START_STATUS + 'cut_hole_chunks 0\n'):
            for name in ('bound', 'boundsparse'):
                rc, lines = self.lines(name=name, status=self.bound_st(cuts_abandoned='1' if name == 'bound' else '0'),
                                       starts=(start,))
                self.assertEqual((rc, lines['bound_premise'][0]), ((0, True), 'ERROR'), (name, start))

    def test_bound_says_no_copies_read_after_the_let_go(self):
        """bound's line printed the copies read after the holder let every
        cut go (review of #123, N3): they are gone from it."""
        rc, lines = self.lines(name='bound', status=self.bound_st(cuts_abandoned='1'))
        self.assertEqual(lines['cuts_abandoned'][0], 'PASS')
        self.assertNotIn('bytes of', lines['cuts_abandoned'][1])
        self.assertNotIn("'268435456'", lines['cuts_abandoned'][1])

    def test_a_daemon_before_version_17_has_no_held_or_premise_line(self):
        for name in ('bound', 'boundsparse'):
            for ver in ('16', ''):
                rc, lines = self.lines(name=name, status=self.bound_st(status_version=ver, cuts_abandoned='1'),
                                       starts=(START_STATUS,), bound_held='')
                self.assertNotIn('bound_premise', lines)
                self.assertNotIn('cut_copied_held', lines)

    def test_edges_must_send_write_zeroes_and_a_discard(self):
        with self.assertRaises(RigError):
            self.lines(name='edges')

    def test_the_holders_error(self):
        with self.assertRaises(RigError):
            self.lines(log='1\tERROR HolderError: no reply to `held` in 300 s\n')

    def test_a_refused_held_at_the_stop(self):
        with self.assertRaises(RigError):
            self.lines(final='refused: busy\n')

    def test_a_wrong_block_is_a_verdict(self):
        """The review of #103, S1: a failed held_content fails the check."""
        blocks, _ = self.wrong_in_mid()
        rc, lines = self.lines(blocks=blocks)
        self.assertEqual((rc, lines['held_content'][0]), ((1, False), 'FAIL'))

    def test_a_wrong_block_is_a_verdict_whatever_the_log_holds_after(self):
        """A write-zeroes that cannot be placed, after every cut, explains
        no wrong block of theirs (Codex on #103)."""
        blocks, bad = self.wrong_in_mid(7)
        recs = self.recs + [{'flags': ['discard'], 'op': 'write_zeroes', 'offset': bad[-1] * 4096, 'bytes': 4096,
                             'ambiguous': {bad[-1]}, 'seq': 10 ** 9, 'i': len(self.recs)}]
        rc, lines = self.lines(blocks=blocks, recs=recs)
        self.assertEqual((rc, lines['held_content'][0]), ((1, False), 'FAIL'))

    def test_a_wrong_block_under_an_unplaced_write_zeroes(self):
        """The rig's error, not a verdict, where every wrong block is
        under it (the store ran the write first, the model the
        write-zeroes)."""
        recs, dcuts = unplaced_log()
        rc, lines = self.lines(recs=recs, dcuts=dcuts, written=UNPLACED_WRITTEN,
                               blocks={1: {1: cdc.ZERO, 2: 'b' * 16}, 2: {3: 'c' * 16}},
                               image={2: 'b' * 16, 3: 'c' * 16})
        self.assertEqual((rc, lines['held_content'][0]), ((0, True), 'ERROR'))
        self.assertIn('blocks [1] (1 in all) were held wrong under a write-zeroes', lines['held_content'][1])

    def test_edges_must_send_both(self):
        """And hold a cut across its write-zeroes: a block of a cut after
        the first, zeroed after the cut's instant and before its write."""
        mid = self.written[len(self.written) // 2]
        b = sorted(self.blocks[mid['number']])[0]
        written = [dict(w, asked=10 ** 12) for w in self.written]
        zeroes = {'flags': ['discard'], 'op': 'write_zeroes', 'offset': b * 4096, 'bytes': 4096, 'ambiguous': set(),
                  'done_ns': 10 ** 12 - 1}
        trim = {'flags': ['trim'], 'offset': 10 ** 8, 'bytes': 4096}
        for extra in ([zeroes], [trim], [dict(zeroes, done_ns=10 ** 12), trim]):
            with self.assertRaises(RigError):
                self.lines(name='edges', recs=self.recs + extra, written=written)
        rc, lines = self.lines(name='edges', recs=self.recs + [zeroes, trim], written=written)
        self.assertEqual((rc, lines['edges'][0]), ((0, False), 'INFO'))
        self.assertIn('1 write-zeroes and 1 discards', lines['edges'][1])
        self.assertIn(f"cut {mid['number']} (1 blocks)", lines['edges'][1])

    def test_copied_blocks(self):
        """A block counts where a write after the cut's instant, applied
        before the holder asked for the cut's write, changed it; not where
        the write left what the cut holds (the review of #103's next look,
        R1)."""
        first, mid = self.written[0], self.written[len(self.written) // 2]
        held = self.blocks[mid['number']]

        def touched(r):
            return [b for b in range(r['offset'] // 4096, (r['offset'] + r['bytes'] - 1) // 4096 + 1)]

        # the first write after the cut's instant into a block of its map
        r = next(r for r in self.recs if 'ns' in r and r['i'] > self.dcuts[mid['number'] - 1]['prefix']
                 and any(b in held for b in touched(r)))
        hit = [b for b in touched(r) if b in held]
        self.assertTrue(hit)
        written = [dict(w, asked=r['ns'] + 1 if w is mid else 0) for w in self.written]
        got = dict((n, (c, z)) for n, c, z in cdc.copied(self.recs, self.dcuts, written, self.blocks))
        self.assertEqual(got[mid['number']], (len(hit), 0))
        self.assertEqual(got[first['number']], (0, 0))
        # asked for before that write: nothing
        early = [dict(w, asked=r['ns'] if w is mid else 0) for w in self.written]
        got = dict((n, (c, z)) for n, c, z in cdc.copied(self.recs, self.dcuts, early, self.blocks))
        self.assertEqual(got[mid['number']], (0, 0))
        # the cut holds what the write left in one of those blocks (its
        # last, so that its own hash is the one compared): that block
        # reads the same from the home
        blocks = {k: dict(m) for k, m in self.blocks.items()}
        b = hit[-1]
        self.assertGreater(touched(r).index(b), 0, 'a write of more than one block, the last of them in the map')
        blocks[mid['number']][b] = r['hashes'][touched(r).index(b)]
        got = dict((n, (c, z)) for n, c, z in cdc.copied(self.recs, self.dcuts, written, blocks))
        self.assertEqual(got[mid['number']], (len(hit) - 1, 0))
        # a log with no hashes: every block a write touched counts, as
        # far as is known
        bare = [{k: v for k, v in x.items() if k != 'hashes'} for x in self.recs]
        got = dict((n, (c, z)) for n, c, z in cdc.copied(bare, self.dcuts, written, blocks))
        self.assertEqual(got[mid['number']], (len(hit), 0))

    def test_copied_blocks_under_a_write_zeroes(self):
        """A block a write-zeroes answered before the write was asked for
        counts where the cut holds other than zeros."""
        a, c = 'a' * 16, 'c' * 16
        recs, dcuts = unplaced_log()
        written = [dict(w, asked=10 ** 6) for w in UNPLACED_WRITTEN]
        zeroes = {'flags': ['discard'], 'op': 'write_zeroes', 'offset': 0, 'bytes': 4 * 4096, 'ambiguous': set(),
                  'done_ns': 10 ** 6 - 1, 'seq': 99, 'i': len(recs)}
        got = cdc.copied(recs + [zeroes], dcuts, written, {1: {1: a, 2: cdc.ZERO}, 2: {3: c}})
        self.assertEqual([(n, x, z) for n, x, z in got], [(1, 1, 1), (2, 1, 1)])

    def test_a_control_missed_is_a_verdict(self):
        """Cuts 1 to 3 with no write after the first: the middle cut's
        image is the cut before's, and is what it was before its write,
        so neither control has anything to catch (the review of #103,
        S1)."""
        a = 'a' * 16
        text = (f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n'
                f'2\t{PID}\trecv\t3\twrite\t8\t8\t-\n3\t{PID}\tapplied\t3\twrite\t-\t-\t-\t{a}\n'
                + ''.join(f'{4 + 3 * k}\t{PID}\trecv\t1\tflush\t0\t0\t-\n'
                          f'{5 + 3 * k}\t{PID}\tbarrier\t1\tflush\t-\t-\t-\n'
                          f'{6 + 3 * k}\t{PID}\tcut\t1\tflush\titself\t{k + 1}\t{5 + k}\n' for k in range(3)))
        recs, dcuts = cdc.records_of(cdc.parse_log(text)[0]['lines'], [])
        written = [{'number': k + 1, 'group': 5 + k, 'opens': 'itself', 'blocks': 1} for k in range(3)]
        blocks = {k + 1: {1: a} for k in range(3)}
        ok, _, controls, _ = cdc.held_content(recs, dcuts, written, blocks, {1: a})
        self.assertTrue(ok)
        self.assertEqual({c: v for c, (v, _) in controls.items()}, {c: 'missed' for c in cdc.CONTENT_CONTROLS})
        rc, lines = self.lines(recs=recs, dcuts=dcuts, written=written, blocks=blocks, image={1: a})
        self.assertEqual(lines['held_content'][0], 'PASS')
        self.assertEqual(rc, (1, False))
        for c in cdc.CONTENT_CONTROLS:
            self.assertEqual(lines[f'ctl_{c}'][0], 'MISSED')
            self.assertIn('DIFFERS', lines[f'ctl_{c}'][1])


class Parse(unittest.TestCase):
    def test_instances(self):
        text = (f'1\t7\tstart\t0\t-\t-\t-\t64\n2\t7\trecv\t3\twrite\t0\t8\t-\n'
                f'3\t8\tstart\t0\t-\t-\t-\t64\n4\t7\tapplied\t3\twrite\t-\t-\t-\n')
        inst = cdc.parse_log(text)
        self.assertEqual([i['pid'] for i in inst], ['7', '8'])
        self.assertEqual([ln['event'] for ln in inst[0]['lines']], ['recv', 'applied'])

    def test_the_columns_of_an_applied_line_since_m2_2b_2(self):
        text = (f'1\t7\tstart\t0\t-\t-\t-\t64\n2\t7\tcuts\t-\t-\t-\t-\toff\n'
                f'3\t7\trecv\t3\twrite\t8\t8\t-\n4\t7\tapplied\t3\twrite\t-\t-\t-\t0123456789abcdef\n'
                f'5\t7\trecv\t4\twrite\t16\t8\t-\n6\t7\tapplied\t4\twrite\t-\t-\t-\t0123456789abcdef\tdata=4096\n')
        recs, _ = cdc.records_of(cdc.parse_log(text)[0]['lines'], [])
        self.assertEqual([r['offset'] for r in recs], [4096, 8192])
        for bad in (f'1\t7\tstart\t0\t-\t-\t-\t64\t9\n',
                    f'1\t7\tstart\t0\t-\t-\t-\t64\n2\t7\tapplied\t3\twrite\t-\t-\t-\ta\tb\tc\n'):
            with self.assertRaises(RigError):
                cdc.parse_log(bad)

    def test_bad_lines(self):
        for text in ('1\t7\tstart\n', f'x\t7\tstart\t0\t-\t-\t-\t64\n', '1\t9\trecv\t3\twrite\t0\t8\t-\n'):
            with self.assertRaises(RigError):
                cdc.parse_log(text)

    def test_an_applied_write_with_no_recv(self):
        text = f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n2\t{PID}\tapplied\t3\twrite\t-\t-\t-\n'
        with self.assertRaises(RigError):
            cdc.records_of(cdc.parse_log(text)[0]['lines'], [])

    def test_a_write_to_a_label_with_no_label_line(self):
        text = (f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n2\t{PID}\trecv\t3\twrite\t256\t8\t-\n'
                f'3\t{PID}\tapplied\t3\twrite\t-\t-\t-\n')
        recs, _ = cdc.records_of(cdc.parse_log(text)[0]['lines'], [])
        with self.assertRaises(RigError):
            cdc.read_of(recs, 512 << 20)(recs[0])

    def test_write_zeroes_at_its_recv_and_a_discard_changes_nothing(self):
        """The daemon keeps a discarded block's content (R6); a
        write-zeroes reads as zeros, placed by its recv line."""
        text = (f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n2\t{PID}\trecv\t3\twrite_zeroes\t8\t8\t-\n'
                f'3\t{PID}\trecv\t4\tdiscard\t16\t8\t-\n')
        recs, _ = cdc.records_of(cdc.parse_log(text)[0]['lines'], [])
        self.assertEqual([(r['flags'], r['offset']) for r in recs], [(['discard'], 4096), (['trim'], 8192)])
        # A trim is for the held cuts' content alone: no write to cut_ref,
        # and nothing it zeroes.
        self.assertFalse(cut_ref.is_write(recs[1]))


    # A label line of eight sectors as the daemon writes it (some 8 KB),
    # cut by a kill -9 after 8012 bytes, the next instance's start line
    # following it with no newline: run 44183715455, takeover, request log
    # line 43866, with its times. There the line began 180 bytes into a
    # page of the file, so that the cut fell on the next page's start.
    LABEL = ('263932738825\t9937\tlabel\t25\twrite\t1047960\t8\t'
             + ('0cb1ba00000000008813000000000000' * 128) + ('0' * 4096))
    BEGIN = '263932000000\t9937\tstart\t0\t-\t-\t-\t64\n'
    RECV = '263932700000\t9937\trecv\t25\twrite\t1047960\t8\t-\n'
    START = '264075526204\t10976\tstart\t1\t-\t-\t-\t64'
    NEXT = '264075546749\t10976\tcuts\t-\t-\t-\t-\ttaken_up\n'

    FILL = '2639321'    # the filler's times, with five digits more

    def filler(self, n):
        """recv lines of the first instance, n bytes in all (n >= 40), between BEGIN and RECV."""
        out, i = [], 0
        while n:
            size = n if n <= 80 else min(44, n - 40)
            pad = size - 27 - len(self.FILL) - len(str(i))
            out.append(f'{self.FILL}{i:05d}\t9937\trecv\t{i}\tread\t' + '1' * pad + '\t8\t-\n')
            n, i = n - size, i + 1
        return ''.join(out)

    def torn(self, lost, start=None, after=None, off=0):
        """The log with the first instance's line `lost` cut short by a kill
        and the next instance's start line after it, where the cut falls
        on a page of the file (off bytes after it, where given) -> (text,
        the torn line's number)."""
        fill = (-(len(self.BEGIN) + len(self.RECV) + len(lost))) % cdc.PAGE
        head = self.BEGIN + self.filler(fill + (cdc.PAGE if fill < 40 else 0) + off) + self.RECV
        return (head + lost + (self.START if start is None else start) + '\n'
                + (self.NEXT if after is None else after)), head.count('\n') + 1

    def retimed(self, f):
        """This case with each time t of its lines, and of LABEL, made f(t)."""
        import copy
        o = copy.copy(self)
        for a in ('LABEL', 'BEGIN', 'RECV', 'START', 'NEXT'):
            setattr(o, a, re.sub(r'^\d+', lambda m: f(m.group(0)), getattr(self, a)))
        o.FILL = f(self.FILL + '00000')[:-5]
        return o

    def test_a_time_of_more_than_20_digits(self):
        """No u64 of nanoseconds has more than 20 digits: such a time is
        the rig's error and not int()'s, whole or after a start line."""
        begin = f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n'
        for digits in (21, 5000):
            with self.subTest(digits=digits):
                with self.assertRaisesRegex(RigError, f'line 2: a time of {digits} digits'):
                    cdc.parse_log(begin + '9' * digits + f'\t{PID}\trecv\t2\tflush\t0\t0\t-\n')
        cdc.parse_log(begin + '9' * 20 + f'\t{PID}\trecv\t2\tflush\t0\t0\t-\n')

    def test_a_tear_on_a_page_of_4_kib(self):
        """A start line at byte 4096, 8192 or 12288 of the file after a
        line cut short is a tear: the page is 4 KiB, written here as a
        number (the review of #115, G1: the fixtures above take the page
        from cdc.PAGE and move with it)."""
        lost = '263932738825\t9937\tlab'
        for at in (4096, 8192, 12288):
            with self.subTest(at=at):
                text = (self.BEGIN + self.filler(at - len(self.BEGIN) - len(self.RECV) - len(lost)) + self.RECV
                        + lost + self.START + '\n' + self.NEXT)
                self.assertEqual(text.index(self.START), at)
                torn = []
                inst = cdc.parse_log(text, torn)
                self.assertEqual([i['pid'] for i in inst], ['9937', '10976'])
                self.assertEqual([x['bytes'] for x in torn], [len(lost)])

    def test_a_label_line_torn_by_a_kill(self):
        self.assertEqual(len(self.LABEL), 8235)    # 4096 bytes in hex after seven columns
        text, n = self.torn(self.LABEL[:8012])
        self.assertEqual((len(text.split('\n')[n - 1]) - len(self.START)) % cdc.PAGE, 8012 % cdc.PAGE)
        torn = []
        inst = cdc.parse_log(text, torn)
        self.assertEqual([i['pid'] for i in inst], ['9937', '10976'])
        self.assertEqual((inst[1]['ns'], inst[1]['line'], inst[1]['device']), (264075526204, n, '1'))
        self.assertEqual({ln['event'] for ln in inst[0]['lines']}, {'recv'})
        self.assertEqual(inst[0]['lines'][-1]['ns'], 263932700000)
        self.assertEqual([ln['event'] for ln in inst[1]['lines']], ['cuts'])
        self.assertEqual(torn, [{'line': n, 'pid': '9937', 'next': '10976', 'bytes': 8012,
                                 'head': '263932738825\t9937\tlabel\t25\twrite\t1047960\t8'}])
        # Where the caller takes no torn line, it is the rig's error.
        with self.assertRaisesRegex(RigError, f'line {n}: not eight to ten columns'):
            cdc.parse_log(text)

    def test_a_line_torn_anywhere_on_a_page(self):
        """What is left of the torn line may end in anything: a hex digit a
        to f, a tab, inside its pid, inside its time (the review of #113,
        T1 and T2)."""
        barrier = '263932738825\t9937\tbarrier\t26\tflush\t-\t-\t0'
        cases = {
            'a hex digit': (self.LABEL[:48], '263932738825\t9937\tlabel\t25\twrite\t1047960\t8\t0cb1b'),
            'the tab before the label': (self.LABEL[:43], '263932738825\t9937\tlabel\t25\twrite\t1047960\t8\t'),
            'a barrier line before its last column': (barrier[:-1], barrier[:-1]),
            'inside the pid': ('263932738825\t99', '263932738825\t99'),
            'after the time': ('263932738825\t', '263932738825\t'),
            'inside the time': ('2639', '2639'),
            # two pages before the tear, a page falls on a digit, and the
            # digits from there to the start line are more than int() takes
            'a line of digits over three pages': ('263932738825\t9937\tlabel\t25\twrite\t1047960\t8\t' + '1' * 9000,
                                                  '263932738825\t9937\tlabel\t25\twrite\t1047960\t8'),
        }
        # and the same after 1000 s of uptime, times of 13 digits (the
        # review of #113's next look, B8)
        later = self.retimed(lambda t: '1' + t)
        for (why, (lost, head)), (o, d) in [(c, (self, '')) for c in cases.items()] + \
                [(c, (later, '1')) for c in cases.items()]:
            with self.subTest(why, digits=12 + len(d)):
                lost, head = d + lost, d + head
                text, n = o.torn(lost)
                torn = []
                inst = cdc.parse_log(text, torn)
                self.assertEqual(torn, [{'line': n, 'pid': '9937', 'next': '10976', 'bytes': len(lost),
                                         'head': '\t'.join(head.split('\t')[:7])}])
                self.assertEqual((inst[1]['ns'], inst[1]['line']), (int(d + '264075526204'), n))
                self.assertEqual(inst[0]['lines'][-1]['ns'], int(d + '263932700000'))
        # Off the page, a tear inside the time is a start line with a time
        # some digits too long, later than the line after it: the rig's error.
        for off in (1, -1):
            with self.subTest('inside the time, off the page', off=off):
                text, n = self.torn('2639', off=off)
                with self.assertRaisesRegex(RigError, f'line {n}: a start line later than the line after it'):
                    cdc.parse_log(text, [])
        text, n = self.torn('2639')
        with self.assertRaisesRegex(RigError, f'line {n}: a start line later than the line after it'):
            cdc.parse_log(text)

    def test_a_torn_line_only_before_a_take_over(self):
        torn = []
        text, n = self.torn(self.LABEL[:8012])
        cdc.parse_log(text, torn)
        self.assertEqual(cdc.torn_detail(torn, {'10976': True}),
                         f"1 lines of the request log cut short by a kill -9 and lost with it; line {n}: pid 9937's "
                         "`263932738825\t9937\tlabel\t25\twrite\t1047960\t8` line after 8012 bytes, then pid 10976's "
                         'start')
        self.assertTrue(cdc.torn_detail([], None).startswith('0 lines'))
        for kinds in ({'10976': False}, {}, None):
            with self.assertRaisesRegex(RigError, 'did not take the device over'):
                cdc.torn_detail(torn, kinds)

    def test_a_torn_line_not_followed_by_a_start(self):
        """Only the next instance's start may follow a torn line, on a page
        of the file and in time between the lines around it, and the torn
        line's daemon writes nothing after it."""
        cut = self.LABEL[:8012]
        bad = {
            'the same instance goes on': self.torn(cut, '264075526204\t9937\trecv\t26\twrite\t0\t8\t-'),
            'a start of a pid already started': self.torn(cut, self.START.replace('10976', '9937')),
            'the start before the last whole line': self.torn(cut, self.START.replace('264075526204',
                                                                                      '263932600000')),
            'the start after the line after it': self.torn(cut, self.START.replace('264075526204',
                                                                                   '264075546750')),
            'the torn line after the start': self.torn(cut.replace('263932738825', '264075526205', 1)),
            'the torn line before the last whole line': self.torn(cut.replace('263932738825', '263932600000', 1)),
            'the start at the end of the log': self.torn(cut, after=''),
            'the start not on a page': self.torn(cut, off=1),
            # half a page off: a page of 2048 bytes would take it (the
            # review of #113's next look, P3)
            'the start half a page off': self.torn(cut, off=2048),
            'the start a page late': self.torn(cut[:-1] + 'x', off=-1),
            'another pid torn': self.torn(cut.replace('\t9937\t', '\t9999\t', 1)),
            'a pid that is not the last instance\'s, cut': self.torn('263932738825\t98'),
            'a whole pid that begins the last instance\'s': self.torn('263932738825\t99\tlabel\t25\twrite\t1047960\t8\t'),
            'the torn line\'s daemon writes after it': self.torn(cut, after=self.NEXT
                                                                 + '264075546750\t9937\trecv\t26\twrite\t0\t8\t-\n'),
            # what is left of the time has more digits than the next
            # line's (the review of #113's next look, B3)
            'a cut time longer than the next line\'s': self.torn('2639327388251'),
            # a start with a leading zero, the next line's time a digit
            # longer than the start's (P6): at 999.99 s and 1000.0 s
            'a start with a leading zero': self.retimed(
                lambda t: {'263932738825': '999980000000', '263932000000': '999900000000',
                           '263932700000': '999970000000', '264075526204': '0999990000000',
                           '264075546749': '1000000000000', '263932100000': '999932100000'}[t]).torn(
                self.LABEL[:8012].replace('263932738825', '999980000000', 1)),
            # what is left of the time begins with 0, which the daemon
            # never writes, though its value lies between the lines around
            # it (the review of #115, G5: T5)
            'a torn time with a leading zero': self.retimed(
                lambda t: {'263932738825': '999980000000', '263932000000': '999900000000',
                           '263932700000': '999970000000', '264075526204': '999990000000',
                           '264075546749': '1000000000000', '263932100000': '999932100000'}[t]).torn(
                self.LABEL[:8012].replace('263932738825', '0999980000000', 1)),
            # a next line with a time no daemon writes (B7): before
            # parse_log reaches it, torn_line must not int() it
            'a next line of 5000 digits': self.torn(cut, after='9' * 5000 + self.NEXT[12:]),
            'a next line of 21 digits': self.torn(cut, after='9' * 21 + self.NEXT[12:]),
        }
        for why, (text, n) in bad.items():
            with self.subTest(why):
                with self.assertRaisesRegex(RigError, f'line {n}: |line {n + 1}: a time of |'
                                            f'line {n + 2}: pid 9937 writes after'):
                    cdc.parse_log(text, [])
        # A tear that left eight columns and a newline parses as a line,
        # and its label is short of its sectors.
        text = self.BEGIN + self.RECV + cut + '\n' + self.START + '\n' + self.NEXT
        torn = []
        inst = cdc.parse_log(text, torn)
        self.assertEqual(torn, [])
        with self.assertRaisesRegex(RigError, 'label line'):
            cdc.records_of(inst[0]['lines'] + [{'ns': 263932738900, 'pid': '9937', 'event': 'applied', 'tag': '25',
                                               'op': 'write', 'sector': '-', 'sectors': '-', 'result': '-',
                                               'extra': [], 'line': 4}], [])


PID2 = '4343'


def split_log(text, k, lose_line=False, shape=None):
    """The log of one instance as two, the daemon killed at its k-th cut's
    flush; the next instance takes the state up and counts on. Where:
    - shape None: after the flush was received; the next instance is
      handed the flush again and cuts it;
    - 'A' (lose_line): after the barrier, the cut line lost and the cut
      counted, so that the next instance counts on past it, which no kill
      leaves (cut_line_missing);
    - 'B': after the barrier line, before the cut line; the cut was not
      stored, and the next instance is handed the flush again and cuts it
      with the same number (unstored_at_kill);
    - 'C': after the cut line, before the state stored the cut: the same;
    - 'stored': after the state stored the cut, before the flush's answer:
      the next instance is handed the flush again and cuts nothing at it."""
    shape = 'A' if lose_line else shape
    lines = text.splitlines()
    ci = [i for i, ln in enumerate(lines) if ln.split('\t')[2] == 'cut'][k - 1]
    assert [lines[ci - 2].split('\t')[2], lines[ci - 1].split('\t')[2]] == ['recv', 'barrier']
    first = {None: lines[:ci - 1], 'A': lines[:ci], 'B': lines[:ci], 'C': lines[:ci + 1],
             'stored': lines[:ci + 1]}[shape]
    rest = {'A': lines[ci + 1:], 'stored': lines[ci - 2:ci] + lines[ci + 1:]}.get(shape, lines[ci - 2:])
    again = {None: 1, 'A': 1, 'B': 3, 'C': 3, 'stored': 2}[shape]
    ns = int(first[-1].split('\t')[0])

    def moved(ln, at=None):
        f = ln.split('\t')
        f[1] = PID2
        if at is not None:
            f[0] = str(at)
        return '\t'.join(f)
    second = [f'{ns + 1}\t{PID2}\tstart\t0\t-\t-\t-\t64', f'{ns + 2}\t{PID2}\tcuts\t-\t-\t-\t-\ttaken_up']
    second += [moved(ln, ns + 3 + j) for j, ln in enumerate(rest[:again])] + [moved(ln) for ln in rest[again:]]
    return '\n'.join(first + second) + '\n'


def split_begun(text, k, pid=PID2, minus=None):
    """The log of one instance as two, the second begun after the k-th
    cut's line as a start that acknowledged a failure does (stage 2c): no
    flush of the first under way, and the second's cut lines count from 1
    again. -> (text, the second's start ns). pid: the second's; minus:
    what its cut lines' numbers lose (k), where the first's state began
    at another cut than the log's first."""
    minus = k if minus is None else minus
    lines = text.splitlines()
    ci = [i for i, ln in enumerate(lines) if ln.split('\t')[2] == 'cut'][k - 1]
    first, rest = lines[:ci + 1], lines[ci + 1:]
    ns = int(first[-1].split('\t')[0])

    def moved(ln, at=None):
        f = ln.split('\t')
        f[1] = pid
        if at is not None:
            f[0] = str(at)
        if f[2] == 'cut':
            f[6] = str(int(f[6]) - minus)
        return '\t'.join(f)
    second = [f'{ns + 1}\t{pid}\tstart\t0\t-\t-\t-\t64', f'{ns + 2}\t{pid}\tcuts\t-\t-\t-\t-\tbegun']
    second += [moved(rest[0], ns + 3)] + [moved(ln) for ln in rest[1:]]
    return '\n'.join(first + second) + '\n', ns + 1


class AcknowledgedFailure(unittest.TestCase):
    """A later start that acknowledged a failure begins a state (stage 2c):
    the fixture life's log split after a cut, the second instance begun."""

    def setUp(self):
        self.records, self.read, self.dev = fixture('life')
        self.cs, at = daemon_cuts_of(self.records, self.read, self.dev)
        text, self.marks = request_log(self.records, self.read, self.dev, at, hashes=True)
        # the first start's cuts line, as a daemon that holds cuts writes it
        start = f'\t{PID}\tstart\t0\t-\t-\t-\t64\n'
        self.text = text.replace(start, f'{start}1015\t{PID}\tcuts\t-\t-\t-\t-\tbegun\n', 1)
        self.k = len(self.cs) // 2

    def judge(self, text):
        inst = cdc.parse_log(text)
        recs, dcuts = cdc.records_of(cdc.log_lines(inst, {PID2: False}, {PID2}), cdc.read_marks(self.marks))
        starts = cdc.epochs(dcuts, recs)
        rread = cdc.read_of(recs, self.dev)
        rcs, _ = cut_ref.cuts(recs, cut_ref.scan(recs, rread, self.dev))
        return inst, recs, dcuts, starts, cdc.reference(rcs, cut_ref.opens(recs, rread, self.dev, rcs))

    def test_the_count_starts_again(self):
        text, _ = split_begun(self.text, self.k)
        inst, recs, dcuts, starts, ref = self.judge(text)
        self.assertEqual([r['begun'] for r in recs if 'instance' in r['flags']], [True])
        self.assertEqual(len(starts), 1)
        self.assertTrue(cdc.compare(dcuts, ref)[0])
        self.assertEqual([d['number'] for d in dcuts], [str(n + 1) for n in range(len(self.cs))])
        self.assertEqual([d['local'] for d in dcuts][self.k:self.k + 2], ['1', '2'])
        self.assertEqual(cdc.numbers_verdict(dcuts)[0], 'PASS')
        self.assertIn('state 2 counts from 1 again', cdc.numbers_verdict(dcuts)[1])
        # the status holds the new state's count
        last = ref[-1]
        st = {'cuts': str(len(self.cs) - self.k), 'cut_group': str(last['txg']),
              'cut_opens': 'itself' if last['itself'] else 'rewind'}
        self.assertTrue(cdc.status_verdict(st, ref, since=starts[0]['i'])[0])
        self.assertFalse(cdc.status_verdict(st, ref)[0])

    def test_a_count_that_goes_on_or_is_wrong(self):
        # pinned on #113: a new state counts from 1 again
        text, _ = split_begun(self.text, self.k)
        lines = text.splitlines()
        for i, ln in enumerate(lines):
            f = ln.split('\t')
            if f[1] == PID2 and f[2] == 'cut':
                f[6] = str(int(f[6]) + self.k)
                lines[i] = '\t'.join(f)
        dcuts = self.judge('\n'.join(lines) + '\n')[2]
        verdict, detail = cdc.numbers_verdict(dcuts)
        self.assertEqual(verdict, 'FAIL')
        self.assertIn(f"carries the number '{self.k + 1}', not 1", detail)
        lines = text.splitlines()
        for i, ln in enumerate(lines):
            f = ln.split('\t')
            if f[1] == PID2 and f[2] == 'cut':
                f[6] = str(int(f[6]) + 1)
                lines[i] = '\t'.join(f)
                break
        self.assertEqual(cdc.numbers_verdict(self.judge('\n'.join(lines) + '\n')[2])[0], 'FAIL')

    def test_held_cuts_keyed_by_state(self):
        text, ns = split_begun(self.text, self.k)
        _, _, dcuts, starts, _ = self.judge(text)
        written = [{'number': 1, 'group': 5, 'opens': 'itself', 'blocks': 2, 'asked': 1},
                   {'number': 1, 'group': 6, 'opens': 'itself', 'blocks': 1, 'asked': ns + 5}]
        h = '0123456789abcdef'
        blocks = f'1\t3\t{h}\n1\t4\t{h}\n1\t9\t{h}\n'
        out, b, stale = cdc.held_by_epoch(written, blocks, dcuts, starts)
        self.assertEqual(stale, [])
        self.assertEqual([w['number'] for w in out], [1, self.k + 1])
        self.assertEqual(b, {1: {3: h, 4: h}, self.k + 1: {9: h}})
        with self.assertRaisesRegex(RigError, 'does not hold the 1 blocks'):
            cdc.held_by_epoch(written, blocks.replace('1\t9', '2\t9'), dcuts, starts)
        with self.assertRaisesRegex(RigError, 'lines after the last cut'):
            cdc.held_by_epoch(written, blocks + f'1\t10\t{h}\n', dcuts, starts)
        written[1]['number'] = 99
        with self.assertRaisesRegex(RigError, 'cut 99 of state 2, which has no cut line'):
            cdc.held_by_epoch(written, blocks.replace('1\t9', '99\t9'), dcuts, starts)

    def test_the_second_instance_begins(self):
        import shutil
        import tempfile
        text, _ = split_begun(self.text, self.k)
        inst, recs, dcuts, _, _ = self.judge(text)
        begun = [True, True]
        good = 'cuts 0\ncut_state begun\ncuts_held 0\nintent_state taken_up\nintent_regions 128\nintent_named_at_start 3\n'
        for second, want in ((good, 0), (good.replace('cut_state begun', 'cut_state taken_up'), 1),
                             (good.replace('intent_state taken_up', 'intent_state begun'), 1),
                             (good.replace('cuts_held 0', 'cuts_held 2'), 1),
                             (good.replace('cuts_held 0\n', ''), 1)):
            d = tempfile.mkdtemp(prefix='cdc-ack-')
            try:
                for k, st in enumerate((START_STATUS, second)):
                    with open(os.path.join(d, f'status-start-{k + 1}.txt'), 'w') as f:
                        f.write(st)
                with open(os.path.join(d, 'holder.log'), 'w') as f:
                    f.write(COMMITTED)
                got = []
                rc = cdc.instance_lines(lambda k, v, t: got.append((k, v, t)), d, inst, dcuts, recs, begun)
                self.assertEqual(rc, want, got)
                self.assertIn('acknowledging a failure', got[1][2])
            finally:
                shutil.rmtree(d)

    def test_a_third_instance_takes_the_new_state_up(self):
        """A take-over after the acknowledged start, past the new state's
        cut 2: its count at the start is the new state's, and the status
        after it counts the new state's cuts (the review of #113, G1)."""
        import shutil
        import tempfile
        text, _ = split_begun(self.text, self.k)
        lines = text.splitlines()
        ci = [i for i, ln in enumerate(lines) if ln.split('\t')[1:3] == [PID2, 'cut']][1]
        ns = int(lines[ci].split('\t')[0])
        pid3 = '4444'
        third = [f'{ns + 1}\t{pid3}\tstart\t0\t-\t-\t-\t64', f'{ns + 2}\t{pid3}\tcuts\t-\t-\t-\t-\ttaken_up']
        third += ['\t'.join([f[0], pid3] + f[2:]) for f in (ln.split('\t') for ln in lines[ci + 1:])]
        inst = cdc.parse_log('\n'.join(lines[:ci + 1] + third) + '\n')
        recs, dcuts = cdc.records_of(cdc.log_lines(inst, {PID2: False, pid3: True}, {PID2}),
                                     cdc.read_marks(self.marks))
        starts = cdc.epochs(dcuts, recs)
        self.assertEqual(cdc.numbers_verdict(dcuts)[0], 'PASS')
        begun = [True, True, False]
        good = 'cuts 0\ncut_state begun\ncuts_held 0\nintent_state taken_up\nintent_regions 128\nintent_named_at_start 3\n'
        for third_status, want in (('cuts 2\ncut_state taken_up\ncuts_held 1\nintent_state taken_up\n', 0),
                                   ('cuts 1\ncut_state taken_up\ncuts_held 1\nintent_state taken_up\n', 1)):
            d = tempfile.mkdtemp(prefix='cdc-ack-')
            try:
                for k, st in enumerate((START_STATUS, good, third_status)):
                    with open(os.path.join(d, f'status-start-{k + 1}.txt'), 'w') as f:
                        f.write(st)
                with open(os.path.join(d, 'holder.log'), 'w') as f:
                    f.write(COMMITTED)
                got = []
                rc = cdc.instance_lines(lambda k, v, t: got.append((k, v, t)), d, inst, dcuts, recs, begun)
                self.assertEqual(rc, want, got)
                self.assertIn('cuts 2 at the start, 2 counted before it' if want == 0 else
                              "cuts '1' at the start, with 2 counted before it", got[2][2])
            finally:
                shutil.rmtree(d)
        # cuts_held at the third start is held to the new state's own
        # numbers and to the releases since it began (Codex and D2 of the
        # review of #116): its cut 2, released before the third start,
        # leaves nothing held; a release of the old state says nothing
        held0 = 'cuts 2\ncut_state taken_up\ncuts_held 0\nintent_state taken_up\n'
        t1, t2 = inst[1]['ns'], inst[2]['ns']
        for why, log, want in (('the new state released its cut 2', COMMITTED + f'{t1 + 1}\t> t9 release 2\n'
                                f'{t2 - 1}\t< t9 ok (0 lines)\n', 0),
                               ('the old state released its cut 5', '1\t> t1 release 5\n3\t< t1 ok (0 lines)\n', 1),
                               ('the release answered after the third start', COMMITTED + f'{t1 + 1}\t> t9 release 2\n'
                                f'{t2 + 1}\t< t9 ok (0 lines)\n', 1)):
            with self.subTest(why):
                d = tempfile.mkdtemp(prefix='cdc-ack-')
                try:
                    for k, st in enumerate((START_STATUS, good, held0)):
                        with open(os.path.join(d, f'status-start-{k + 1}.txt'), 'w') as f:
                            f.write(st)
                    with open(os.path.join(d, 'holder.log'), 'w') as f:
                        f.write(log)
                    got = []
                    rc = cdc.instance_lines(lambda k, v, t: got.append((k, v, t)), d, inst, dcuts, recs, begun)
                    self.assertEqual(rc, want, got)
                    if want:
                        self.assertIn('wanted at least 1: cut 2 was counted before it', got[2][2])
                finally:
                    shutil.rmtree(d)
        # The status after it counts the new state's cuts: since the
        # acknowledged start, whichever instance counted them.
        rread = cdc.read_of(recs, self.dev)
        rcs, _ = cut_ref.cuts(recs, cut_ref.scan(recs, rread, self.dev))
        ref = cdc.reference(rcs, cut_ref.opens(recs, rread, self.dev, rcs))
        self.assertTrue(cdc.compare(dcuts, ref)[0])
        last = ref[-1]
        st = {'cuts': str(len(self.cs) - self.k), 'cut_group': str(last['txg']),
              'cut_opens': 'itself' if last['itself'] else 'rewind'}
        self.assertTrue(cdc.status_verdict(st, ref, since=starts[-1]['i'])[0], cdc.status_verdict(st, ref,
                                                                                                    since=starts[-1]['i']))

    def test_a_state_through_two_starts(self):
        """Four instances: the second begins a state, the third takes it up
        and counts no cut, the fourth takes it up again. At the fourth
        start the state's cuts and releases are those since the second:
        its cut 2, released while the second served, leaves nothing held;
        not released, it must be held, though the third counted nothing."""
        import shutil
        import tempfile
        text, _ = split_begun(self.text, self.k)
        lines = text.splitlines()
        ci = [i for i, ln in enumerate(lines) if ln.split('\t')[1:3] == [PID2, 'cut']][1]
        ns = int(lines[ci].split('\t')[0])
        pid3, pid4 = '4444', '5555'
        later = [f'{ns + 1}\t{pid3}\tstart\t0\t-\t-\t-\t64', f'{ns + 2}\t{pid3}\tcuts\t-\t-\t-\t-\ttaken_up',
                 f'{ns + 3}\t{pid4}\tstart\t0\t-\t-\t-\t64', f'{ns + 4}\t{pid4}\tcuts\t-\t-\t-\t-\ttaken_up']
        later += ['\t'.join([f[0], pid4] + f[2:]) for f in (ln.split('\t') for ln in lines[ci + 1:])]
        inst = cdc.parse_log('\n'.join(lines[:ci + 1] + later) + '\n')
        self.assertEqual(len(inst), 4)
        recs, dcuts = cdc.records_of(cdc.log_lines(inst, {PID2: False, pid3: True, pid4: True}, {PID2}),
                                     cdc.read_marks(self.marks))
        cdc.epochs(dcuts, recs)
        self.assertEqual(cdc.numbers_verdict(dcuts)[0], 'PASS')
        begun = [True, True, False, False]
        good = 'cuts 0\ncut_state begun\ncuts_held 0\nintent_state taken_up\nintent_regions 128\nintent_named_at_start 3\n'
        third = 'cuts 2\ncut_state taken_up\ncuts_held 1\nintent_state taken_up\n'
        fourth = 'cuts 2\ncut_state taken_up\ncuts_held 0\nintent_state taken_up\n'
        t1, t2 = inst[1]['ns'], inst[2]['ns']
        for why, log, statuses, want in (
                ('cut 2 released while the second served', COMMITTED + f'{t1 + 1}\t> t9 release 2\n'
                 f'{t2 - 1}\t< t9 ok (0 lines)\n', (good, fourth, fourth), 0),
                ('cut 2 not released', COMMITTED, (good, third, fourth), 1)):
            with self.subTest(why):
                d = tempfile.mkdtemp(prefix='cdc-ack-')
                try:
                    for k, st in enumerate((START_STATUS,) + statuses):
                        with open(os.path.join(d, f'status-start-{k + 1}.txt'), 'w') as f:
                            f.write(st)
                    with open(os.path.join(d, 'holder.log'), 'w') as f:
                        f.write(log)
                    got = []
                    rc = cdc.instance_lines(lambda k, v, t: got.append((k, v, t)), d, inst, dcuts, recs, begun)
                    self.assertEqual(rc, want, got)
                    self.assertEqual(len(got), 4)
                    if not want:
                        self.assertIn('cuts 2 at the start, 2 counted before it', got[3][2])
                    else:
                        self.assertEqual([v for _, v, _ in got], ['PASS', 'PASS', 'PASS', 'FAIL'], got)
                        self.assertIn('wanted at least 1: cut 2 was counted before it', got[3][2])
                finally:
                    shutil.rmtree(d)

    def test_kinds_with_the_acknowledgement(self):
        text = f'{PID}\tadded\n{PID2}\tadded\tacknowledged\n'
        self.assertEqual(cdc.read_kinds(text), {PID: False, PID2: False})
        self.assertEqual(cdc.read_acknowledged(text), {PID2})
        with self.assertRaises(RigError):
            cdc.read_kinds(f'{PID2}\tadded\tacked\n')


class FirstCommit(unittest.TestCase):
    def test_the_first_release_answered(self):
        self.assertEqual(cdc.first_commit(COMMITTED), 3)
        self.assertIsNone(cdc.first_commit('1\t> t1 held\n2\t< t1 ok (1 lines)\n3\t> t2 release 1\n'))
        self.assertIsNone(cdc.first_commit('1\t> t2 release 1\n2\t< t2 refused: not uploading\n'))
        self.assertEqual(cdc.first_commit('1\t> t2 release 1\n2\t< t2 refused: x\n3\t> t3 release 2\n'
                                          '4\tleft\n5\t< t3 ok (0 lines)\n'), 5)

    def test_the_first_of_several_and_only_a_release(self):
        """The plants F4-F6 of the second look at #111: the first release
        answered, not the last; a write's `ok` is no commit (every real log
        has one before its release); a line that is not a time and a text
        is passed over, not the end of the reading."""
        two = '1\t> t2 release 1\n2\t< t2 ok (0 lines)\n9\t> t3 release 2\n10\t< t3 ok (0 lines)\n'
        self.assertEqual(cdc.first_commit(two), 2)
        write = '1\t> t1 write 1 /img\n2\t< t1 ok (0 lines)\n3\t> t2 release 1\n4\t< t2 ok (0 lines)\n'
        self.assertEqual(cdc.first_commit(write), 4)
        self.assertIsNone(cdc.first_commit('1\t> t1 write 1 /img\n2\t< t1 ok (0 lines)\n'))
        self.assertEqual(cdc.first_commit('a line torn\n1\t> t2 release 1\n2\t< t2 ok (0 lines)\n'), 2)
        self.assertEqual(cdc.first_commit('1\tx\ty\n1\t> t2 release 1\n2\t< t2 ok (0 lines)\n'), 2)

    def test_the_releases_answered(self):
        """releases (S2's reading of the holder's log; the review of #116):
        each release the daemon answered `ok`, at the answer's time, by its
        token; a refused one is none; a write's answer is none; a line
        that is not a time and a text is passed over."""
        log = ('1\t> t1 write 1 /img\n2\t< t1 ok (0 lines)\n'
               '3\t> t2 release 1\n4\t> t3 release 2\n'
               'a line torn\n1\tx\ty\n'
               '5\t< t3 ok (0 lines)\n6\t< t2 refused: not uploading\n'
               '7\t> t4 release 9\n8\t< t4 ok (0 lines)\n')
        self.assertEqual(cdc.releases(log), [(5, 2), (8, 9)])
        self.assertEqual(cdc.releases(COMMITTED), [(3, 1)])
        self.assertEqual(cdc.releases(''), [])


class FailureLine(unittest.TestCase):
    def run_on(self, text):
        import shutil
        import tempfile
        d = tempfile.mkdtemp(prefix='cdc-fail-')
        try:
            with open(os.path.join(d, 'failure.tsv'), 'w') as f:
                f.write(text)
            got = []
            rc = cdc.failure_line(lambda k, v, t: got.append((k, v, t)), d)
            return rc, got
        finally:
            shutil.rmtree(d)

    def test_failure(self):
        rc, got = self.run_on('cuts_held\t2\nfailed_rc\t3\nrefused_rc\t4\n')
        self.assertEqual((rc, got[0][:2]), (0, ('failure', 'PASS')))
        rc, got = self.run_on('cuts_held\t2\nfailed_rc\t3\nrefused_rc\t0\n')
        self.assertEqual((rc, got[0][1]), (1, 'FAIL'))
        self.assertIn('ended with 0, wanted 4', got[0][2])
        rc, got = self.run_on('cuts_held\t2\nfailed_rc\t1\nrefused_rc\t4\n')
        self.assertEqual(rc, 1)
        for bad in ('cuts_held\t0\nfailed_rc\t3\nrefused_rc\t4\n', 'failed_rc\t3\nrefused_rc\t4\n', 'x\n'):
            with self.assertRaises(RigError):
                self.run_on(bad)


class TwoInstances(unittest.TestCase):
    """A request log of two instances of the daemon (stage 2b), from the
    fixture life's log split at a cut."""

    def setUp(self):
        self.records, self.read, self.dev = fixture('life')
        self.cs, at = daemon_cuts_of(self.records, self.read, self.dev)
        self.text, self.marks = request_log(self.records, self.read, self.dev, at, hashes=True)
        self.k = len(self.cs) // 2

    def judge(self, text, taken_over=True):
        inst, self.unstored = cdc.unstored_at_kill(cdc.parse_log(text))
        lines = cdc.log_lines(inst, {PID2: taken_over})
        recs, dcuts = cdc.records_of(lines, cdc.read_marks(self.marks))
        rread = cdc.read_of(recs, self.dev)
        rcs, taken = cut_ref.cuts(recs, cut_ref.scan(recs, rread, self.dev))
        ref = cdc.reference(rcs, cut_ref.opens(recs, rread, self.dev, rcs))
        return inst, recs, dcuts, ref

    def test_a_take_over_between_a_flushs_receipt_and_its_barrier(self):
        inst, recs, dcuts, ref = self.judge(split_log(self.text, self.k))
        self.assertEqual(len(inst), 2)
        self.assertEqual([r['taken_over'] for r in recs if 'instance' in r['flags']], [True])
        ok, detail = cdc.compare(dcuts, ref)
        self.assertTrue(ok, detail)
        self.assertEqual(len(ref), len(self.cs))
        self.assertEqual(cdc.numbers_verdict(dcuts)[0], 'PASS')
        # The flush received before the kill is void: one receipt of its
        # tag carries the cut, the one in the second instance.
        b = next(r['i'] for r in recs if 'instance' in r['flags'])
        self.assertGreater(ref[self.k - 1]['prefix'], b)

    def test_the_rules_tell_a_kept_mark(self):
        inst, recs, dcuts, ref = self.judge(split_log(self.text, self.k))
        rread = cdc.read_of(recs, self.dev)
        ubs = cut_ref.scan(recs, rread, self.dev)
        dropped, _ = cut_ref.cuts(recs, ubs, 'mark-dropped')
        self.assertEqual(len(dropped), len(ref) - 1)
        kept, _ = cut_ref.cuts(recs, ubs, 'mark-kept')
        self.assertEqual(len(kept), len(ref))

    def test_a_created_device_drops_the_mark(self):
        """The same log, the second instance having created the device:
        the reference has no cut at the flush, and the daemon's line
        there is a verdict."""
        _, _, dcuts, ref = self.judge(split_log(self.text, self.k), taken_over=False)
        self.assertEqual(len(ref), len(self.cs) - 1)
        self.assertFalse(cdc.compare(dcuts, ref)[0])

    def test_a_cut_counted_and_its_line_lost_at_the_kill(self):
        _, recs, dcuts, ref = self.judge(split_log(self.text, self.k, lose_line=True))
        self.assertFalse(cdc.compare(dcuts, ref)[0])
        self.assertEqual(cdc.numbers_verdict(dcuts)[0], 'FAIL')
        self.assertIn(f'no line of cut {self.k}', cdc.cut_line_missing(dcuts, ref, recs))
        # a daemon that skips a number with no cut lost is not excused
        _, recs, dcuts, ref = self.judge(split_log(self.text, self.k))
        self.assertIsNone(cdc.cut_line_missing(dcuts[:self.k - 1] + dcuts[self.k:], ref, recs))

    def test_a_missing_cut_line_by_hand(self):
        """cut_line_missing names one missing line, of the cut at the last
        barrier before the kill, where the next instance counts past it;
        anything else is a verdict for compare (the plants K3 and K4 of
        the review of #111)."""
        flush = lambda i: {'i': i, 'flags': ['flush']}    # noqa: E731
        records = [flush(0), flush(1), {'i': 2, 'flags': []}, flush(3), {'i': 4, 'flags': []},
                   {'i': 5, 'flags': ['instance']}, flush(6), flush(7)]
        after = [{'prefix': 7, 'number': '3'}]
        ref = [{'prefix': 1, 'txg': 5}, {'prefix': 3, 'txg': 6}, {'prefix': 7, 'txg': 7}]
        got = cdc.cut_line_missing([{'prefix': 1, 'number': '1'}] + after, ref, records)
        self.assertIn('no line of cut 2 (group 6)', got)
        # the next instance counts on from the cut whose line is there
        self.assertIsNone(cdc.cut_line_missing([{'prefix': 1, 'number': '1'}, {'prefix': 7, 'number': '2'}], ref,
                                               records))
        # the reference's cut the daemon has no line of is not at the last
        # barrier before the kill
        ref2 = [{'prefix': 0, 'txg': 4}, {'prefix': 1, 'txg': 5}, {'prefix': 7, 'txg': 7}]
        self.assertIsNone(cdc.cut_line_missing([{'prefix': 0, 'number': '1'}] + after, ref2, records))
        # two cuts with no line
        ref3 = [{'prefix': 0, 'txg': 4}, {'prefix': 1, 'txg': 5}, {'prefix': 3, 'txg': 6}, {'prefix': 7, 'txg': 7}]
        self.assertIsNone(cdc.cut_line_missing([{'prefix': 0, 'number': '1'}] + after, ref3, records))

    def test_a_kill_before_the_state_stored_the_cut(self):
        """Killed after the barrier line (window B), or after the cut line
        (C), before the state stored the cut: the next instance is handed
        the flush again and cuts it with the same number at the same group.
        The flush is one with no barrier, the first cut line none, and the
        daemon is right (the review of #111, D1)."""
        for shape in ('B', 'C'):
            with self.subTest(shape):
                inst, recs, dcuts, ref = self.judge(split_log(self.text, self.k, shape=shape))
                self.assertEqual([n['shape'] for n in self.unstored], [shape])
                ok, detail = cdc.compare(dcuts, ref)
                self.assertTrue(ok, detail)
                self.assertEqual(len(dcuts), len(self.cs))
                self.assertEqual(cdc.numbers_verdict(dcuts)[0], 'PASS')
                b = next(r['i'] for r in recs if 'instance' in r['flags'])
                self.assertGreater(ref[self.k - 1]['prefix'], b)
                self.assertIn('1 flushes killed after their barrier and before their answer', cdc.unstored_detail(self.unstored))
                # As the log stood, a verdict against the right daemon.
                inst = cdc.parse_log(split_log(self.text, self.k, shape=shape))
                recs, dcuts = cdc.records_of(cdc.log_lines(inst, {PID2: True}), cdc.read_marks(self.marks))
                rread = cdc.read_of(recs, self.dev)
                rcs, _ = cut_ref.cuts(recs, cut_ref.scan(recs, rread, self.dev))
                self.assertFalse(cdc.compare(dcuts, cdc.reference(rcs, cut_ref.opens(recs, rread, self.dev,
                                                                                       rcs)))[0])

    def test_a_kill_after_the_state_stored_the_cut(self):
        """Killed after the state stored cut k and before the flush's
        answer: the next instance is handed the flush again and cuts
        nothing there; its next cut is k + 1. The cut line stands."""
        inst, recs, dcuts, ref = self.judge(split_log(self.text, self.k, shape='stored'))
        self.assertEqual(self.unstored, [])
        ok, detail = cdc.compare(dcuts, ref)
        self.assertTrue(ok, detail)
        self.assertEqual(cdc.numbers_verdict(dcuts)[0], 'PASS')
        b = next(r['i'] for r in recs if 'instance' in r['flags'])
        self.assertLess(dcuts[self.k - 1]['prefix'], b)

    def killed_at_the_mark(self, stored, other=True):
        """The log killed after the `applied` line of the first uberblock
        write of cut k's group, before its answer (the review of #115,
        F2). The next instance takes the state up, is handed another flush
        first (other), and then the write again. stored: the state had
        stored the mark, and that flush carries cut k; else it has no cut,
        and the group's own flush does."""
        lines = self.text.splitlines()
        cuts = [i for i, ln in enumerate(lines) if ln.split('\t')[2] == 'cut']
        ci = cuts[self.k - 1]
        wi = next(i for i in range(cuts[self.k - 2], ci) if lines[i].split('\t')[2] == 'label') - 1
        self.assertEqual([ln.split('\t')[2] for ln in lines[wi:wi + 4]], ['recv', 'label', 'applied', 'commit'])
        first, rest = lines[:wi + 3], lines[wi:]
        ns = int(first[-1].split('\t')[0])

        def moved(ln):
            f = ln.split('\t')
            f[1] = PID2
            return '\t'.join(f)
        second = [f'{ns + 1}\t{PID2}\tstart\t0\t-\t-\t-\t64', f'{ns + 2}\t{PID2}\tcuts\t-\t-\t-\t-\ttaken_up']
        cut = lines[ci].split('\t')
        if other:
            second += [f'{ns + 3}\t{PID2}\trecv\t9\tflush\t0\t0\t-', f'{ns + 4}\t{PID2}\tbarrier\t9\tflush\t-\t-\t-']
            if stored:
                second.append('\t'.join([str(ns + 5), PID2, 'cut', '9'] + cut[4:]))
        second += [moved(ln) for j, ln in enumerate(rest, wi) if not (stored and other and j == ci)]
        return '\n'.join(first + second) + '\n'

    def test_a_kill_before_the_state_stored_the_mark(self):
        """Killed after a marking write's `applied` line, before the state
        stored the mark: the next instance, handed another flush first,
        cuts nothing there and cuts at the group's own flush after the
        write comes again. The first `applied` line is taken out (window
        M), and the daemon is right; as the log stood, the reference kept
        the mark over the take-over and cut at the other flush (the review
        of #115, F2: its scenario M1)."""
        text = self.killed_at_the_mark(stored=False)
        inst, recs, dcuts, ref = self.judge(text)
        self.assertEqual([n['shape'] for n in self.unstored], ['M'])
        ok, detail = cdc.compare(dcuts, ref)
        self.assertTrue(ok, detail)
        self.assertEqual(cdc.numbers_verdict(dcuts)[0], 'PASS')
        self.assertIn('1 writes killed after their applied line', cdc.unstored_detail(self.unstored))
        self.assertNotIn('by construction', cdc.unstored_detail(self.unstored))
        self.assertNotIn('by construction', cdc.unstored_detail(self.unstored, 'life'))
        # takeover's kills have no flush in flight (the review of #317)
        t = cdc.unstored_detail([], 'takeover')
        self.assertTrue(t.startswith('0 flushes killed after their barrier'), t)
        self.assertIn('0 by construction in takeover: its take-over kill comes after the writer stopped, a sync '
                      'and a quiet pool, and its second kill under zfs_nocacheflush, so no flush is in flight at '
                      'either', t)
        self.assertIn('taken as a write not applied', cdc.unstored_detail(self.unstored))
        inst = cdc.parse_log(text)
        recs, dcuts = cdc.records_of(cdc.log_lines(inst, {PID2: True}), cdc.read_marks(self.marks))
        rread = cdc.read_of(recs, self.dev)
        rcs, _ = cut_ref.cuts(recs, cut_ref.scan(recs, rread, self.dev))
        self.assertFalse(cdc.compare(dcuts, cdc.reference(rcs, cut_ref.opens(recs, rread, self.dev, rcs)))[0])
        # with no other flush first (M0) the daemon is right either way
        self.judge(self.killed_at_the_mark(stored=False, other=False))
        self.assertEqual([n['shape'] for n in self.unstored], ['M'])

    def test_a_kill_after_the_state_stored_the_mark(self):
        """Killed after the state stored the mark, before the write's
        answer: the other flush carries the cut, and the line stands."""
        inst, recs, dcuts, ref = self.judge(self.killed_at_the_mark(stored=True))
        self.assertEqual(self.unstored, [])
        ok, detail = cdc.compare(dcuts, ref)
        self.assertTrue(ok, detail)
        # one that then cuts nothing at either flush is a verdict
        lines = self.killed_at_the_mark(stored=False).splitlines()
        j = next(i for i, ln in enumerate(lines) if ln.split('\t')[1:3] == [PID2, 'cut'])
        _, _, dcuts, ref = self.judge('\n'.join(lines[:j] + lines[j + 1:]) + '\n')
        self.assertFalse(cdc.compare(dcuts, ref)[0])

    def test_a_cut_line_that_is_not_cut_again(self):
        """The barrier and cut line of window C kept where the next
        instance does not cut the same number, and window B's barrier kept
        where the next instance counts on past one more, for the errors
        and verdicts after. The same number at another group is window C
        (the review of #115, R1: a created device cuts K at a later
        group), and the reference judges where it falls."""
        def first_cut(text, f):
            lines = text.splitlines()
            j = next(i for i, ln in enumerate(lines) if ln.split('\t')[1:3] == [PID2, 'cut'])
            c = lines[j].split('\t')
            lines[j] = '\t'.join(f(c))
            return '\n'.join(lines) + '\n'
        _, _, dcuts, ref = self.judge(first_cut(split_log(self.text, self.k, shape='C'),
                                                lambda c: c[:7] + [str(int(c[7]) + 1)]))
        self.assertEqual([n['shape'] for n in self.unstored], ['C'])
        ok, detail = cdc.compare(dcuts, ref)
        self.assertFalse(ok)
        self.assertIn(f'cut {self.k}: ', detail)
        self.judge(first_cut(split_log(self.text, self.k, shape='C'), lambda c: c[:6] + [str(int(c[6]) + 1)] + c[7:]))
        self.assertEqual(self.unstored, [])
        self.judge(split_log(self.text, self.k, shape='A'))
        self.assertEqual(self.unstored, [])
        # A start that acknowledged a failure counts from 1: its first cut
        # says nothing of the cut before it.
        inst = cdc.parse_log(split_log(self.text, self.k, shape='C'))
        self.assertEqual(cdc.unstored_at_kill(inst, {PID2})[1], [])
        self.assertEqual([n['shape'] for n in cdc.unstored_at_kill(
            cdc.parse_log(split_log(self.text, self.k, shape='B')), {PID2})[1]], ['B'])

    def test_the_kill_window_by_hand(self):
        """unstored_at_kill on instances made by hand (the review of #115,
        G4): an acknowledged start says nothing of the barrier before it,
        and begins its own count; a cut line is shape C only right behind
        its own flush's barrier."""
        def inst(pid, *lines):
            return {'pid': pid, 'lines': [{'event': e, 'tag': tag, 'sectors': n, 'result': g, 'line': i}
                                          for i, (e, tag, n, g) in enumerate(lines)]}
        cut = lambda tag, n, g: ('cut', tag, n, g)    # noqa: E731
        barrier = lambda tag: ('barrier', tag, '-', '-')    # noqa: E731
        first = inst(PID, cut(1, '4', '10'), cut(2, '5', '11'), barrier(3))
        # an acknowledged next start whose first cut is two past the last:
        # it counts from 1, so this is no count past one more (U4)
        _, notes = cdc.unstored_at_kill([first, inst(PID2, cut(1, '7', '12'))], {PID2})
        self.assertEqual([n['shape'] for n in notes], ['B'])
        # an acknowledged start that counted nothing and was killed at a
        # barrier: the next counts on from its 0, and a first cut 2 is past
        # one more, the barrier kept for that error (U11)
        out, notes = cdc.unstored_at_kill([inst(PID, cut(1, '4', '10')), inst(PID2, barrier(1)),
                                           inst('9999', cut(1, '2', '12'))], {PID2})
        self.assertEqual((notes, [ln['event'] for ln in out[1]['lines']]), ([], ['barrier']))
        # the cut line behind another flush's barrier, or behind no barrier,
        # is kept though the next instance cuts the same number at the same
        # group (U10, U15)
        for why, tail in (("another flush's barrier", [barrier(3), cut(2, '5', '11')]),
                          ('a receipt', [('recv', 2, '0', '0'), cut(2, '5', '11')])):
            with self.subTest(why):
                out, notes = cdc.unstored_at_kill([inst(PID, cut(1, '4', '10'), *tail),
                                                   inst(PID2, cut(1, '5', '11'))])
                self.assertEqual((notes, len(out[0]['lines'])), ([], 3))
        out, notes = cdc.unstored_at_kill([inst(PID, cut(1, '4', '10'), barrier(2), cut(2, '5', '11')),
                                           inst(PID2, cut(1, '5', '11'))])
        self.assertEqual(([n['shape'] for n in notes], len(out[0]['lines'])), (['C'], 1))
        # the next instance killed too before it cut: the next cut line of
        # the state, in the third, says whether K was stored (R1's C2) ...
        killed = inst(PID, cut(1, '4', '10'), barrier(2), cut(2, '5', '11'))
        out, notes = cdc.unstored_at_kill([killed, inst(PID2, ('recv', 1, '0', '0')),
                                           inst('9999', cut(1, '5', '11'))])
        self.assertEqual(([n['shape'] for n in notes], len(out[0]['lines'])), (['C'], 1))
        out, notes = cdc.unstored_at_kill([killed, inst(PID2, ('recv', 1, '0', '0')),
                                           inst('9999', cut(1, '6', '12'))])
        self.assertEqual(notes, [])
        # ... unless a start that acknowledged a failure comes first
        out, notes = cdc.unstored_at_kill([killed, inst(PID2, ('recv', 1, '0', '0')),
                                           inst('9999', cut(1, '5', '11'))], {PID2})
        self.assertEqual(notes, [])
        # window B: the third counts on past one more, and the barrier is
        # kept for that error
        out, notes = cdc.unstored_at_kill([inst(PID, cut(1, '4', '10'), barrier(2)), inst(PID2, ('recv', 1, '0', '0')),
                                           inst('9999', cut(1, '6', '12'))])
        self.assertEqual((notes, out[0]['lines'][-1]['event']), ([], 'barrier'))
        # window M: an instance that ends on a write's applied line, the
        # write applied again by the next before any cut (F2), and not where
        # the next applies other content there or acknowledged a failure
        def w(i, ev, tag, h=None, at='464'):
            return {'event': ev, 'tag': tag, 'op': 'write', 'sector': at, 'sectors': '8', 'result': '-',
                    'extra': [h] if h else [], 'line': i}
        died = {'pid': PID, 'lines': [w(1, 'recv', '3'), w(2, 'applied', '3', 'ab' * 8)]}
        for h, at, acked, want in (('ab' * 8, '464', (), ['M']), ('cd' * 8, '464', (), []), ('ab' * 8, '976', (), []),
                                   ('ab' * 8, '464', {PID2}, [])):
            with self.subTest(h=h, at=at, acked=acked):
                nxt = {'pid': PID2, 'lines': [w(3, 'recv', '5', at=at), w(4, 'applied', '5', h)]}
                out, notes = cdc.unstored_at_kill([died, nxt], acked)
                self.assertEqual(([n['shape'] for n in notes], len(out[0]['lines'])), (want, 2 - len(want)))
        # A flush received before the second applied line had the stored
        # mark, whether it cuts before or after that line; one received
        # after it has the second's (the review of #116, D1: Ma to Md).
        def f(i, ev, tag, n='-'):
            return {'event': ev, 'tag': tag, 'op': 'flush', 'sector': 'itself' if ev == 'cut' else '0',
                    'sectors': n, 'result': '26' if ev == 'cut' else '-', 'extra': [], 'line': i}
        again = [w(3, 'recv', '5'), w(4, 'applied', '5', 'ab' * 8)]
        for why, lines, want in (
                ('Ma: the flush first, no cut', [f(1, 'recv', '7'), f(2, 'barrier', '7')] + again, ['M']),
                ('Mb: the flush first, a cut', [f(1, 'recv', '7'), f(2, 'barrier', '7'), f(3, 'cut', '7', '13')]
                 + again, []),
                ('Mc: the write first, the flush received while it was on the threads, a cut after it',
                 [w(1, 'recv', '5'), f(2, 'recv', '7'), w(3, 'applied', '5', 'ab' * 8), f(4, 'barrier', '7'),
                  f(5, 'cut', '7', '13')], []),
                ('Md: as Mc, no cut', [w(1, 'recv', '5'), f(2, 'recv', '7'), w(3, 'applied', '5', 'ab' * 8),
                                       f(4, 'barrier', '7')], ['M']),
                ('a flush received after the second applied line cuts',
                 again + [f(5, 'recv', '7'), f(6, 'barrier', '7'), f(7, 'cut', '7', '13')], ['M']),
                ("the early flush's tag reused after the second applied line",
                 [f(1, 'recv', '7'), f(2, 'barrier', '7')] + again + [f(5, 'recv', '7'), f(6, 'barrier', '7'),
                                                                      f(7, 'cut', '7', '13')], ['M']),
                ('an early flush cuts after a later one was received',
                 [w(1, 'recv', '5'), f(2, 'recv', '7'), w(3, 'applied', '5', 'ab' * 8), f(4, 'recv', '8'),
                  f(5, 'barrier', '7'), f(6, 'cut', '7', '13')], [])):
            with self.subTest(why):
                out, notes = cdc.unstored_at_kill([died, {'pid': PID2, 'lines': lines}])
                self.assertEqual(([n['shape'] for n in notes], len(out[0]['lines'])), (want, 2 - len(want)))

    def test_what_the_first_instance_did_not_finish(self):
        """A write received and not applied, and a write-zeroes behind a
        flush with no barrier, when the instance ended: the kernel hands
        both to the next, which places them."""
        z = cdc.ZERO
        text = (f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n2\t{PID}\tcuts\t-\t-\t-\t-\tbegun\n'
                f'3\t{PID}\trecv\t1\twrite\t8\t8\t-\n'
                f'4\t{PID}\trecv\t2\tflush\t0\t0\t-\n5\t{PID}\trecv\t3\twrite_zeroes\t16\t8\t-\n'
                f'6\t{PID2}\tstart\t0\t-\t-\t-\t64\n7\t{PID2}\tcuts\t-\t-\t-\t-\ttaken_up\n'
                f'8\t{PID2}\trecv\t1\twrite\t8\t8\t-\n9\t{PID2}\tapplied\t1\twrite\t-\t-\t-\t{z}\n'
                f'10\t{PID2}\trecv\t2\tflush\t0\t0\t-\n11\t{PID2}\trecv\t3\twrite_zeroes\t16\t8\t-\n'
                f'12\t{PID2}\tbarrier\t2\tflush\t-\t-\t-\n')
        recs, _ = cdc.records_of(cdc.log_lines(cdc.parse_log(text), {PID2: True}), [])
        kinds = [('instance' if 'instance' in r['flags'] else r['flags'][0] if r['flags'] else 'write') for r in recs]
        self.assertEqual(kinds, ['receipt', 'instance', 'write', 'receipt', 'flush', 'discard'])

    def test_nothing_of_the_first_instance_carries_over(self):
        """What the first instance received and did not finish is not the
        next one's: a flush with no barrier holds back none of its
        requests, a write with no `applied` line is none of its writes,
        and its last barrier is no barrier of its cut lines (the plants
        C2 to C4 of the review of #111)."""
        z = cdc.ZERO
        first = (f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n2\t{PID}\tcuts\t-\t-\t-\t-\tbegun\n'
                 f'3\t{PID}\trecv\t4\tflush\t0\t0\t-\n4\t{PID}\tbarrier\t4\tflush\t-\t-\t-\n'
                 f'5\t{PID}\tcut\t4\tflush\titself\t1\t5\n'
                 f'6\t{PID}\trecv\t1\twrite\t8\t8\t-\n7\t{PID}\trecv\t2\tflush\t0\t0\t-\n'
                 f'10\t{PID2}\tstart\t0\t-\t-\t-\t64\n11\t{PID2}\tcuts\t-\t-\t-\t-\ttaken_up\n')

        def records(rest):
            return cdc.records_of(cdc.log_lines(cdc.parse_log(first + rest), {PID2: True}), [])[0]

        def kinds(recs):
            return [('instance' if 'instance' in r['flags'] else r['flags'][0] if r['flags'] else 'write')
                    for r in recs]
        # a write-zeroes the next instance receives with no flush of its
        # own waiting is placed at its receipt, not behind the old flush
        recs = records(f'12\t{PID2}\trecv\t13\twrite_zeroes\t8\t8\t-\n'
                       f'13\t{PID2}\trecv\t11\twrite\t32\t8\t-\n14\t{PID2}\tapplied\t11\twrite\t-\t-\t-\t{z}\n')
        self.assertEqual(kinds(recs), ['receipt', 'flush', 'receipt', 'instance', 'discard', 'write'])
        # ... and over the old instance's write, which is not pending
        self.assertEqual(recs[4]['ambiguous'], set())
        # the old instance's write is applied by none of the next's lines
        with self.assertRaisesRegex(RigError, 'line 10: write 1 applied with no recv before it'):
            records(f'12\t{PID2}\tapplied\t1\twrite\t-\t-\t-\t{z}\n')
        # nor does the old instance's barrier stand before the next's cut
        with self.assertRaisesRegex(RigError, 'line 10: a cut that does not follow its own barrier'):
            records(f'12\t{PID2}\tcut\t4\tflush\titself\t2\t5\n')

    def test_instances_do_not_interleave(self):
        """A serve begins once the one before has ended: a line of the
        first instance after the second's start is the rig's error (the
        plant C9 of the review of #111)."""
        text = (f'1\t{PID}\tstart\t0\t-\t-\t-\t64\n2\t{PID}\tcuts\t-\t-\t-\t-\tbegun\n'
                f'3\t{PID2}\tstart\t0\t-\t-\t-\t64\n4\t{PID}\trecv\t2\tflush\t0\t0\t-\n'
                f'5\t{PID2}\tcuts\t-\t-\t-\t-\ttaken_up\n')
        with self.assertRaisesRegex(RigError, f'line 3: pid {PID2} started before pid {PID}\'s last line '
                                    '\\(line 4\\)'):
            cdc.log_lines(cdc.parse_log(text), {PID2: True})

    def test_the_log_must_say_which_took_over(self):
        text = split_log(self.text, self.k)
        with self.assertRaises(RigError):
            cdc.log_lines(cdc.parse_log(text), None)
        with self.assertRaises(RigError):
            cdc.log_lines(cdc.parse_log(text), {'1': True})
        with self.assertRaises(RigError):
            cdc.parse_log(text + f'99999999\t{PID2}\tstart\t0\t-\t-\t-\t64\n')
        with self.assertRaises(RigError):
            cdc.read_kinds('4343\ttaken over\n')
        self.assertEqual(cdc.read_kinds('4343\ttaken-over\n7\tadded\n'), {'4343': True, '7': False})

    def test_instance_lines(self):
        import shutil
        import tempfile
        inst, recs, dcuts, _ = self.judge(split_log(self.text, self.k))
        inst[0]['lines'].insert(0, {'event': 'cuts', 'result': 'begun'})
        second = (f'cuts {self.k - 1}\ncut_state taken_up\ncuts_held 1\nintent_state taken_up\nintent_regions 128\n'
                  'intent_named_at_start 3\n')
        # With no release answered before the second start, the daemon
        # begins the intent map anew ("the intent map has no committed
        # cut"), and may: either is taken (the push run of 78b4dac).
        late = f'1\t> t1 release 1\n{inst[1]["ns"] + 1}\t< t1 ok (0 lines)\n'
        begun_map = second.replace('intent_state taken_up', 'intent_state begun')
        for starts, want, log in (((START_STATUS, second), 0, COMMITTED),
                                  ((START_STATUS, begun_map), 1, COMMITTED),
                                  ((START_STATUS, begun_map), 0, late),
                                  ((START_STATUS, second), 0, late),
                                  ((START_STATUS, second.replace(f'cuts {self.k - 1}', f'cuts {self.k - 2}')), 1,
                                   COMMITTED),
                                  ((START_STATUS.replace('cut_state begun', 'cut_state taken_up'), second), 1,
                                   COMMITTED),
                                  # the state's newest cut, not released, is
                                  # held across the start (the review of
                                  # #115, S2) ...
                                  ((START_STATUS, second.replace('cuts_held 1', 'cuts_held 0')), 1, COMMITTED),
                                  ((START_STATUS, second.replace('cuts_held 1\n', '')), 1, COMMITTED),
                                  ((START_STATUS, second.replace('cuts_held 1', 'cuts_held 2')), 0, COMMITTED),
                                  # ... and none need be once it was released
                                  ((START_STATUS, second.replace('cuts_held 1', 'cuts_held 0')), 0,
                                   f'1\t> t1 release {self.k - 1}\n{inst[1]["ns"] - 1}\t< t1 ok (0 lines)\n'),
                                  ((START_STATUS, second.replace('cuts_held 1', 'cuts_held 0')), 1,
                                   f'1\t> t1 release {self.k - 2}\n{inst[1]["ns"] - 1}\t< t1 ok (0 lines)\n'),
                                  ((START_STATUS, second.replace('cuts_held 1', 'cuts_held 0')), 1,
                                   f'1\t> t1 release {self.k - 1}\n{inst[1]["ns"] + 1}\t< t1 ok (0 lines)\n')):
            d = tempfile.mkdtemp(prefix='cdc-inst-')
            try:
                for k, st in enumerate(starts):
                    with open(os.path.join(d, f'status-start-{k + 1}.txt'), 'w') as f:
                        f.write(st)
                with open(os.path.join(d, 'holder.log'), 'w') as f:
                    f.write(log)
                got = []
                rc = cdc.instance_lines(lambda k, v, t: got.append((k, v, t)), d, inst, dcuts, recs)
                self.assertEqual(rc, want, got)
                self.assertEqual([k for k, _, _ in got], ['instance_1', 'instance_2'])
                if log in (COMMITTED, late):
                    self.assertEqual('no cut committed before it' in got[1][2], log is late)
                if 'cuts_held 1' not in starts[1] and want:
                    self.assertIn(f'wanted at least 1: cut {self.k - 1} was counted before it and not released',
                                  got[1][2])
            finally:
                shutil.rmtree(d)
        # A start that created the device takes the state up too, and holds
        # its newest cut as a take-over does (S2 is not the take-over's
        # alone; the review of #116).
        inst, recs, dcuts, _ = self.judge(split_log(self.text, self.k), taken_over=False)
        inst[0]['lines'].insert(0, {'event': 'cuts', 'result': 'begun'})
        for held, want in (('cuts_held 1', 0), ('cuts_held 0', 1)):
            d = tempfile.mkdtemp(prefix='cdc-inst-')
            try:
                for k, st in enumerate((START_STATUS, second.replace('cuts_held 1', held))):
                    with open(os.path.join(d, f'status-start-{k + 1}.txt'), 'w') as f:
                        f.write(st)
                with open(os.path.join(d, 'holder.log'), 'w') as f:
                    f.write(COMMITTED)
                got = []
                rc = cdc.instance_lines(lambda k, v, t: got.append((k, v, t)), d, inst, dcuts, recs)
                self.assertEqual(rc, want, got)
                self.assertIn('created the device', got[1][2])
            finally:
                shutil.rmtree(d)

    def test_instance_lines_and_the_commit(self):
        """The plants L3, L4, L6, L7, L9, L10 and L13 of the second look at
        #111: what a start's intent map may say, by where the first commit
        falls (the holder's log, on the request log's clock)."""
        import copy
        import shutil
        import tempfile
        inst, recs, dcuts, _ = self.judge(split_log(self.text, self.k))
        inst[0]['lines'].insert(0, {'event': 'cuts', 'result': 'begun'})
        t0, t1 = inst[0]['ns'], inst[1]['ns']
        second = (f'cuts {self.k - 1}\ncut_state taken_up\ncuts_held 1\nintent_state taken_up\nintent_regions 128\n'
                  'intent_named_at_start 3\n')
        begun_map = second.replace('intent_state taken_up', 'intent_state begun')
        between = f'1\t> t1 release 1\n{(t0 + t1) // 2}\t< t1 ok (0 lines)\n'   # after the first start
        late = f'1\t> t1 release 1\n{t1 + 1}\t< t1 ok (0 lines)\n'               # after the second
        none = '1\t> t1 held\n2\t< t1 ok (1 lines)\n'                             # no release at all
        first_taken = START_STATUS.replace('intent_state begun', 'intent_state taken_up')
        cuts_begun = copy.deepcopy(inst)
        for ln in cuts_begun[1]['lines']:
            if ln['event'] == 'cuts':
                ln['result'] = 'begun'
        self.assertIn('cuts', [ln['event'] for ln in inst[1]['lines']])
        cases = (
            # L6, L7: a commit between the two starts; the second must take the map up
            ('between, a begun map', inst, (START_STATUS, begun_map), between, 1),
            ('between, taken up', inst, (START_STATUS, second), between, 0),
            # L4: with no release at all, the map may be begun anew
            ('no release, a begun map', inst, (START_STATUS, begun_map), none, 0),
            # L9: where the map takes either, the cuts line still says taken_up
            ('late, the cuts line begun', cuts_begun, (START_STATUS, second), late, 1),
            # L10: where the map takes either, it must say one of the two
            ('late, the map off', inst, (START_STATUS, second.replace('taken_up\nintent_regions',
                                                                       'off\nintent_regions')), late, 1),
            ('late, the map not said', inst, (START_STATUS, second.replace('intent_state taken_up\n', '')),
             late, 1),
            # L3, L13: the first start's map is begun, whenever the commit
            ('late, the first start takes the map up', inst, (first_taken, second), late, 1),
            ('committed, the first start takes the map up', inst, (first_taken, second), COMMITTED, 1),
        )
        for name, ins, starts, log, want in cases:
            with self.subTest(name):
                d = tempfile.mkdtemp(prefix='cdc-inst-')
                try:
                    for k, st in enumerate(starts):
                        with open(os.path.join(d, f'status-start-{k + 1}.txt'), 'w') as f:
                            f.write(st)
                    with open(os.path.join(d, 'holder.log'), 'w') as f:
                        f.write(log)
                    got = []
                    rc = cdc.instance_lines(lambda k, v, t: got.append((k, v, t)), d, ins, dcuts, recs)
                    self.assertEqual(rc, want, got)
                finally:
                    shutil.rmtree(d)


class NoFlush(unittest.TestCase):
    def test_groups_synced_with_no_flush_and_not_cut(self):
        recs = [{'i': 0, 'flags': ['mark'], 'mark': 'noflush-begin'}, {'i': 1, 'flags': []},
                {'i': 2, 'flags': []}, {'i': 3, 'flags': ['mark'], 'mark': 'noflush-end'}, {'i': 4, 'flags': []}]
        taken = [{'record': 1, 'txg': 7}, {'record': 2, 'txg': 8}, {'record': 4, 'txg': 9}]
        ks, left = cdc.noflush_kstats({1: [6, 7, 8, 9]}, recs, taken, [{'txg': 8}, {'txg': 9}])
        self.assertEqual((ks, left), ({1: [6, 8, 9]}, [7]))
        with self.assertRaises(RigError):
            cdc.noflush_kstats({}, recs[:2], taken, [])
        # a group not cut after the span is not one of them (the plants N2
        # and N3 of the review of #111)
        recs.append({'i': 5, 'flags': []})
        ks, left = cdc.noflush_kstats({1: [6, 7, 8, 9, 10]}, recs, taken + [{'record': 5, 'txg': 10}],
                                      [{'txg': 8}, {'txg': 9}])
        self.assertEqual((ks, left), ({1: [6, 8, 9, 10]}, [7]))


class Status(unittest.TestCase):
    REF = [{'txg': 5, 'itself': True, 'prefix': 3}, {'txg': 9, 'itself': False, 'prefix': 7}]

    def test_as_the_reference(self):
        st = cdc.read_status('version 12\ncuts 2\ncut_group 9\ncut_opens rewind\n')
        self.assertTrue(cdc.status_verdict(st, self.REF)[0])

    def test_each_value(self):
        for text in ('cuts 3\ncut_group 9\ncut_opens rewind\n', 'cuts 2\ncut_group 8\ncut_opens rewind\n',
                     'cuts 2\ncut_group 9\ncut_opens itself\n', 'cuts 2\n'):
            ok, detail = cdc.status_verdict(cdc.read_status(text), self.REF)
            self.assertFalse(ok, text)

    def test_no_cut(self):
        self.assertTrue(cdc.status_verdict(cdc.read_status('cuts 0\n'), [])[0])

    def test_the_cuts_since_a_new_state(self):
        """Since a start that began a state, the count is of the reference's
        cuts after it, not before (the plant S3 of the review of #113)."""
        ref = self.REF + [{'txg': 11, 'itself': False, 'prefix': 9}]
        self.assertTrue(cdc.status_verdict(cdc.read_status('cuts 2\ncut_group 11\ncut_opens rewind\n'), ref,
                                           since=5)[0])
        self.assertFalse(cdc.status_verdict(cdc.read_status('cuts 1\ncut_group 11\ncut_opens rewind\n'), ref,
                                            since=5)[0])
        self.assertFalse(cdc.status_verdict(cdc.read_status('cuts 3\ncut_group 11\ncut_opens rewind\n'), ref,
                                            since=5)[0])

    def test_a_status_written_before_the_last_cut(self):
        """Run 43675273810: the status read at once after the export was
        one write behind (cuts 22 of 26). The rig reads it a second later.
        The values decide; the time only says why they differ (the review
        of #99, S3: age_ms is a difference of /proc/uptime, which ticks
        every 10 ms)."""
        last = cdc.read_status('cuts 2\ncut_group 9\ncut_opens rewind\nage_ms 80\n')
        stale = cdc.read_status('cuts 1\ncut_group 5\ncut_opens itself\nage_ms 80\n')
        ms = 1_000_000
        times = [100 * ms, 300 * ms]
        latest = cdc.status_window(last, f'{400 * ms}\t{420 * ms}\n')
        self.assertEqual(latest, 350 * ms)
        self.assertTrue(cdc.status_verdict(last, self.REF, times, latest)[0])
        ok, detail = cdc.status_verdict(stale, self.REF, times, latest)
        self.assertFalse(ok)
        self.assertNotIn('before the daemon', detail)
        latest = cdc.status_window(stale, f'{350 * ms}\t{360 * ms}\n')
        ok, detail = cdc.status_verdict(stale, self.REF, times, latest)
        self.assertFalse(ok)
        self.assertIn('before the daemon\'s last cut line, after at most 1 of 2', detail)
        # A right status whose window, read early, ends before the last
        # cut line: the clock's tick, not the daemon.
        self.assertTrue(cdc.status_verdict(last, self.REF, times, 299 * ms)[0])

    def test_no_time_for_the_status(self):
        for st, text in (('age_ms 3\n', ''), ('age_ms 3\n', '5\tx\n'), ('cuts 1\n', '5\t6\n'),
                         ('age_ms 3\n', '6\t5\n')):
            with self.assertRaises(RigError):
                cdc.status_window(cdc.read_status(st), text)


class Numbers(unittest.TestCase):
    def cuts(self, *nums):
        return [{'number': n, 'line': k + 10} for k, n in enumerate(nums)]

    def test_numbers(self):
        self.assertEqual(cdc.numbers_verdict(self.cuts('1', '2', '3'))[0], 'PASS')
        self.assertEqual(cdc.numbers_verdict(self.cuts('-', '-'))[0], 'INFO')
        self.assertEqual(cdc.numbers_verdict([])[0], 'INFO')
        for wrong in (('1', '3'), ('2', '3'), ('1', '1'), ('1', '-')):
            self.assertEqual(cdc.numbers_verdict(self.cuts(*wrong))[0], 'FAIL', wrong)

    def test_every_line_of_a_new_state(self):
        """A new state's lines after its first are held to its count too
        (the plant N5 of the review of #113)."""
        def states(*nums):
            return [{'number': str(k + 1), 'local': n, 'epoch': e, 'line': k + 10}
                    for k, (e, n) in enumerate(nums)]
        self.assertEqual(cdc.numbers_verdict(states((0, '1'), (0, '2'), (1, '1'), (1, '2'), (1, '3')))[0], 'PASS')
        verdict, detail = cdc.numbers_verdict(states((0, '1'), (0, '2'), (1, '1'), (1, '3')))
        self.assertEqual(verdict, 'FAIL')
        self.assertIn("cut line 4 (request log line 13) carries the number '3'", detail)


class AcrossStarts(unittest.TestCase):
    """held_across_start and across_failure on a few records made by hand."""

    A, B, C = 'a' * 16, 'b' * 16, 'c' * 16

    def records(self, hashes=True):
        def wr(i, ns, block, h, n=1):
            r = {'i': i, 'ns': ns, 'flags': [], 'pos': 0, 'offset': block * 4096, 'bytes': n * 4096}
            if hashes:
                r['hashes'] = h
            return r
        # a record `instance` marks each start after the first
        return [{'i': 0, 'ns': 0, 'flags': [], 'op': 'flush'},
                wr(1, 10, 1, [self.A]),
                wr(2, 20, 1, [self.B]),            # after cut 1's instant (prefix 1): changes block 1
                wr(3, 30, 2, [self.A, None], 2),   # block 2 as the cut holds it; block 3 in part
                {'i': 4, 'ns': 40, 'flags': ['instance']},
                wr(5, 50, 4, [self.C])]            # after the next start: not the copies' doing

    def test_held_across_start(self):
        recs = self.records()
        dcuts = [{'number': '1', 'prefix': 1}, {'number': '2', 'prefix': 3}, {'number': '-', 'prefix': 3}]
        blocks = {1: {1: self.A, 2: self.A, 3: self.A, 4: self.A}, 2: {1: self.B}}
        # cut 1 written after the second start, cut 2 before it
        written = [{'number': 1, 'asked': 45}, {'number': 2, 'asked': 35}]
        # block 1 differs; block 2 is as the cut holds it; block 3, written
        # in part, is not known
        self.assertEqual(cdc.held_across_start(recs, dcuts, written, blocks), [(1, 1, 2, 1)])
        # both after: cut 2 (counted after block 1's write) has nothing changed
        written = [{'number': 1, 'asked': 45}, {'number': 2, 'asked': 46}]
        self.assertEqual(cdc.held_across_start(recs, dcuts, written, blocks), [(1, 1, 2, 1), (2, 1, 2, 0)])
        # a log with no hashes: nothing is known to differ
        self.assertEqual(cdc.held_across_start(self.records(hashes=False), dcuts, written, blocks)[0], (1, 1, 2, 0))
        # a block written back to the cut's content before the next start
        # is read from the home, not from a copy (Codex on #115)
        back = recs[:4] + [{'i': 4, 'ns': 35, 'flags': [], 'pos': 0, 'offset': 4096, 'bytes': 4096,
                            'hashes': [self.A]}] + [dict(r, i=r['i'] + 1) for r in recs[4:]]
        self.assertEqual(cdc.held_across_start(back, dcuts, written, blocks)[0], (1, 1, 2, 0))
        # ... and one a write-zeroes touched last is not known
        zeroed = recs[:4] + [{'i': 4, 'ns': 35, 'flags': ['discard'], 'op': 'write_zeroes', 'offset': 4096,
                              'bytes': 4096}] + [dict(r, i=r['i'] + 1) for r in recs[4:]]
        self.assertEqual(cdc.held_across_start(zeroed, dcuts, written, blocks)[0], (1, 1, 2, 0))
        # a block outside the cut's map is not counted, and one written in
        # part and then whole is known again (the review of #115, G5: H7 and
        # L7)
        more = recs[:4] + [{'i': 4, 'ns': 33, 'flags': [], 'pos': 0, 'offset': 3 * 4096, 'bytes': 4096,
                            'hashes': [self.C]},
                           {'i': 5, 'ns': 34, 'flags': [], 'pos': 0, 'offset': 5 * 4096, 'bytes': 4096,
                            'hashes': [self.C]}] + [dict(r, i=r['i'] + 2) for r in recs[4:]]
        self.assertEqual(cdc.held_across_start(more, dcuts, written, blocks)[0], (1, 1, 2, 2))
        # a write received before a write-zeroes that left its block
        # unplaced and applied after it in the log: the store ran it first,
        # and the block may hold zeros (the review of #115, R2); one
        # received after the write-zeroes places the block again
        def zeroed_by(*writes):
            z = {'i': 4, 'ns': 33, 'flags': ['discard'], 'op': 'write_zeroes', 'offset': 4096, 'bytes': 4096,
                 'ambiguous': {1}, 'seq': 20}
            ws = [{'i': 5 + j, 'ns': 34 + j, 'flags': [], 'pos': 0, 'offset': 4096, 'bytes': 4096, 'hashes': [h],
                   'seq': seq} for j, (seq, h) in enumerate(writes)]
            return recs[:4] + [z] + ws + [dict(r, i=r['i'] + 1 + len(ws)) for r in recs[4:]]
        self.assertEqual(cdc.held_across_start(zeroed_by((19, self.C)), dcuts, written, blocks)[0], (1, 1, 2, 0))
        self.assertEqual(cdc.held_across_start(zeroed_by((21, self.C)), dcuts, written, blocks)[0], (1, 1, 2, 1))
        self.assertEqual(cdc.held_across_start(zeroed_by((19, self.C), (22, self.B)), dcuts, written, blocks)[0],
                         (1, 1, 2, 1))
        # a cut counted by the second instance is no cut held across it
        dcuts = [{'number': '1', 'prefix': 5}]
        self.assertEqual(cdc.held_across_start(recs, dcuts, [{'number': 1, 'asked': 60}], blocks), [])
        # a written cut with no cut line is passed over
        self.assertEqual(cdc.held_across_start(recs, [], [{'number': 1, 'asked': 60}], blocks), [])

    def test_across_failure(self):
        Z = cdc.ZERO
        dcuts = [{'number': '1', 'epoch': 0}, {'number': '2', 'epoch': 0}, {'number': '3', 'epoch': 1},
                 {'number': '4', 'epoch': 1}]
        blocks = {1: {1: self.A, 2: self.A}, 2: {2: self.B}, 3: {1: self.A, 2: self.B, 3: Z, 4: self.C},
                  4: {1: self.C}}
        written = [{'number': n} for n in (1, 2, 3, 4)]
        # block 3 reads zeros in the old image; block 4 differs
        self.assertEqual(cdc.across_failure(dcuts, written, blocks), (3, 4, 1))
        # the first written of the new state, not the first counted
        self.assertEqual(cdc.across_failure(dcuts, [w for w in written if w['number'] != 3], blocks), (4, 1, 1))
        # an old cut not written is not in the image
        self.assertEqual(cdc.across_failure(dcuts, [w for w in written if w['number'] != 2], blocks), (3, 4, 2))
        # nothing of the new state written
        self.assertIsNone(cdc.across_failure(dcuts, written[:2], blocks))
        self.assertIsNone(cdc.across_failure(dcuts, [], blocks))


class Expected(unittest.TestCase):
    def test_the_table(self):
        self.assertEqual(set(cdc.EXPECTED), set(cdc.CONTROLS))
        for ctl in cdc.LISTS + ('early',):
            self.assertEqual(cdc.EXPECTED[ctl], {r: 'caught' for r in cdc.RECS}, ctl)
        for ctl in ('txg-alone', 'count-repeats', 'previous'):
            self.assertEqual(set(cdc.EXPECTED[ctl]), set(cdc.RECS), ctl)
        # where each rule must be told for sure
        self.assertEqual(cdc.EXPECTED['txg-alone']['rewind'], 'caught')
        self.assertEqual(cdc.EXPECTED['count-repeats']['multihost'], 'caught')


class Unplaced(unittest.TestCase):
    """What the log cannot place makes a failed `cuts` the rig's error (the
    review of #99, S4, and Codex's two findings)."""
    def test_unplaced(self):
        dev = 512 << 20
        recs = [{'flags': ['flush'], 'op': 'flush', 'offset': 0, 'bytes': 0},
                {'flags': ['discard'], 'op': 'write_zeroes', 'offset': 1 << 20, 'bytes': 4096}]
        self.assertEqual(cdc.unplaced(recs, dev), [])
        recs += [{'flags': ['flush'], 'op': 'fua_flush', 'offset': 0, 'bytes': 0},
                 {'flags': ['discard'], 'op': 'write_zeroes', 'offset': 200 << 10, 'bytes': 4096}]
        self.assertEqual(cdc.unplaced(recs, dev), ['1 flushes after a write with FUA', '1 write-zeroes over a label'])


class ExcusedWiring(unittest.TestCase):
    def test_main_puts_the_excused_groups_from_the_kstats_it_judges(self):
        # As the cut rig (the lead's terms on #226; S2 of #229's review).
        test_cut_check.assert_kstat_wiring(self, cdc.main, counted=True)

    def test_sessions_are_judged_by_the_groups_counted_before_the_no_flush_ones_go(self):
        # Astra on #229's a600cc1: noflush_kstats may empty a session's
        # committed groups; "none counted" must read those before it.
        t = test_cut_check.tree(cdc.main)
        sv = test_cut_check.calls(t, 'session_verdicts')
        self.assertEqual([[(k.arg, ast.unparse(k.value)) for k in c.keywords] for c in sv], [[('counted', 'counted')]])
        assigned = [n for n in ast.walk(t) if isinstance(n, ast.Assign) and ast.unparse(n.targets[0]) == 'counted']
        self.assertEqual([ast.unparse(n.value) for n in assigned], ['kstats'])
        noflush = [n for n in ast.walk(t) if isinstance(n, ast.Assign) and test_cut_check.calls(n, 'noflush_kstats')]
        self.assertEqual(len(noflush), 1)
        self.assertLess(assigned[0].lineno, noflush[0].lineno, 'counted must be taken before the no-flush groups go')


class HeldAtATakenUpStart(unittest.TestCase):
    """The `takeover` pin on `cuts_held` (M4.2): a start that took the state
    up holds at least one cut, or none only where the start counted itself in
    `discard_start_whole` and abandoned the held cut."""

    def test_none_held_with_a_counted_start_whole_and_an_abandoned_cut_passes(self):
        self.assertIsNone(cdc.held_cuts_problem({'cuts_held': '0', 'discard_start_whole': '1', 'cuts_abandoned': '1'}))

    def test_none_held_with_no_start_whole_counted_fails(self):
        for st in ({'cuts_held': '0', 'cuts_abandoned': '1'},
                   {'cuts_held': '0', 'discard_start_whole': '0', 'cuts_abandoned': '1'}):
            self.assertIsNotNone(cdc.held_cuts_problem(st), st)

    def test_none_held_with_no_cut_abandoned_fails(self):
        for ab in ('0', ''):
            st = {'cuts_held': '0', 'discard_start_whole': '1', 'cuts_abandoned': ab}
            self.assertIsNotNone(cdc.held_cuts_problem(st), st)

    def test_a_held_cut_passes_with_or_without_a_start_whole(self):
        self.assertIsNone(cdc.held_cuts_problem({'cuts_held': '1', 'discard_start_whole': '1', 'cuts_abandoned': '0'}))
        self.assertIsNone(cdc.held_cuts_problem({'cuts_held': '2'}))

    def test_a_cuts_held_that_is_not_a_number_fails(self):
        for held in ('', 'x', '-1'):
            st = {'cuts_held': held, 'discard_start_whole': '1', 'cuts_abandoned': '1'}
            self.assertIsNotNone(cdc.held_cuts_problem(st), st)


if __name__ == '__main__':
    unittest.main()
