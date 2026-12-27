#!/usr/bin/env python3
"""Tests of eff_check.py, the efficiency harness's judge (plan §3, §5 to §8; step 5), on small fixtures.

A fixture is a run directory built here as the recording leaves it: the
proxy's log, the refs bodies decoded, the commits' parents, the log, the
maps and each commit's facts. Every pin has a planted fault that must
FAIL it; every control must be CAUGHT on the base fixture; the fixtures
of B1 and B2 (the refs races) are each a test.
"""
import contextlib
import io
import os
import shutil
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import eff_check  # noqa: E402
import replay_check  # noqa: E402

P = 'skynbd/v1/VOL/'
REFS = P + 'refs'
SEG_LEN = 65536


def hx(i):
    return f'{i:02x}' * 32


class Fx:
    """A run, built request by request."""

    def __init__(self):
        self.lines = []           # dicts, in seq order
        self.bodies = {}          # seq -> decoded state lines, or None (undecodable)
        self.incomplete = set()
        self.commits = {}         # hex -> parent hex or None
        self.state = None         # the last ok refs state
        self.etag = None
        self.expiry = 1000
        self.order = []           # commits swapped, in order
        self.segs = {}            # commit -> [(id, len)]
        self.pending = []         # segments PUT for the next commit
        self.lost_phase = False
        self.total_delta = 0
        self.listing_override = None
        self.map_override = {}
        self.facts_override = {}
        self.parent_override = {}
        self.aged_group = 99      # the pool's last group at the aging's end: below B's (100)
        self.backlog = None       # the commits of the catch-up, oldest first (None: B alone)
        # B, the first commit past G (hx(0), group 100), is made before the first commit asked for; the
        # tail T, its child (the first commit asked for, group 101), is c0 (docs/skyzfs-m4-t0c-plan.md §1).
        self.with_b = True
        self.c0_index = 1
        self.store = {'state': 'room', 'phase': 'after_ck', 'cause': 'none', 'fs_free': 80 << 30,
                      'reserve': 5028970496, 'floor': 20 << 30, 'bucket': 1 << 30, 'cap': 32 << 30,
                      'limit': 32 << 30, 'n507': 0, 'put_lines': 0, 'proxy_notes': 0}
        self.backlog_file = True
        # An encrypted volume: the status says `encryption 1` and each map `segment_bytes stored` (labelled: None,
        # as the status says; else what every map does whatever the status).
        self.encrypted = False
        self.labelled = None
        # The window's opening: head's group past the aging's last (catchup.txt).
        self.catchup = {'state': 'opened', 'head_group': 100, 'aged_group': 99, 'seconds': 70, 'limit': 1800,
                        'put_lines': 0, 'proxy_notes': 0}

    # ---- requests
    def req(self, method, key, offered, received=None, outcome='ok', status=None, if_match='-', etag='-'):
        seq = len(self.lines) + 1
        received = offered if received is None else received
        status = status or {'ok': '200', 'refused': '412', 'aborted': '-'}[outcome]
        self.lines.append({'seq': seq, 'method': method, 'key': key, 'offered': offered, 'received': received,
                           'wire': received + 100, 'status': status, 'outcome': outcome, 'if_match': if_match,
                           'etag': etag})
        return seq

    def refs_put(self, state, outcome='ok', if_match=None, incomplete=False):
        if if_match is None:
            if_match = self.etag if self.etag else '*none*'
        seq = len(self.lines) + 1
        etag = f'"e{seq}"' if outcome == 'ok' else '-'
        self.req('PUT', REFS, 300, received=150 if incomplete else 300, outcome=outcome,
                 status=None if outcome != 'refused' else '412', if_match=if_match, etag=etag)
        self.bodies[seq] = None if state is None else state_lines(state)
        if incomplete:
            self.incomplete.add(seq)
        if outcome == 'ok':
            self.state, self.etag = state, etag
        return seq

    def new_state(self, head=None, owner=True, row=None, base=None):
        base = base or self.state or {'head': None, 'gen': 0, 'row': None, 'expiry': 0, 'snap': None}
        s = dict(base)
        if head is not None:
            s['head'], s['gen'] = head, base['gen'] + 1
            s['row'] = row or head
        if owner:
            self.expiry += 1
            s['expiry'] = self.expiry
        return s

    def segment(self, i, n=SEG_LEN, outcome='ok', received=None):
        sid = f'S{i:04d}'
        self.req('PUT', f'{P}seg/{sid}', n, received=received, outcome=outcome,
                 status='503' if outcome == 'refused' else None)
        if outcome == 'ok':
            self.pending.append((sid, n))
        return sid

    def commit_object(self, h, parent):
        self.req('PUT', f'{P}node/{h[:8]}', 4096)
        self.req('PUT', f'{P}commit/{h}', 500)
        self.commits[h] = parent

    def commit(self, i, segs=2, renew_between=False):
        if self.with_b and not self.order and i != 0:
            self.commit(0)                    # B, then a renewal, as base() does after each swap
            self.renew()
        h = hx(i)
        parent = self.state['head'] if self.state else None
        for k in range(segs):
            self.segment(i * 10 + k)
        self.commit_object(h, parent)
        self.segs[h] = list(self.pending)
        self.pending = []
        if renew_between:
            self.renew()
        self.swap(h)
        return h

    def swap(self, h, outcome='ok', if_match=None):
        st = self.new_state(head=h)
        seq = self.refs_put(st, outcome=outcome, if_match=if_match)
        if outcome == 'ok':
            self.order.append(h)
        return seq

    def renew(self, outcome='ok', if_match=None, base=None):
        return self.refs_put(self.new_state(base=base), outcome=outcome, if_match=if_match)

    def get(self, key):
        self.req('GET', key, 0)

    # ---- the files
    def write(self, k):
        d = tempfile.mkdtemp(prefix='eff-fx-')
        os.makedirs(os.path.join(d, 'refs-bodies'))
        os.makedirs(os.path.join(d, 'refs-decoded'))
        os.makedirs(os.path.join(d, 'map'))
        os.makedirs(os.path.join(d, 'facts'))
        cols = eff_check.PUT_COLS
        puts = [r for r in self.lines if r['method'] == 'PUT']
        with open(os.path.join(d, 'put-log.tsv'), 'w') as f:
            # In the order the requests ended: seq order, but for a line with `done` (a place in it).
            for i, r in sorted(enumerate(self.lines), key=lambda x: x[1].get('done', x[1]['seq'])):
                r = {'ns_begin': i * 10, 'ns_end': i * 10 + 5, **r}
                f.write('\t'.join(str(r[c]) for c in cols) + '\n')
            f.write('total\t%d\t%d\t%d\t%d\n' % (len(puts), sum(r['offered'] for r in puts) + self.total_delta,
                                                 sum(r['received'] for r in puts), sum(r['wire'] for r in puts)))
        with open(os.path.join(d, 'refs-key.txt'), 'w') as f:
            f.write(REFS + '\n')
        for seq, ls in self.bodies.items():
            open(os.path.join(d, 'refs-bodies', f'{seq}.bin'), 'wb').close()
            if seq in self.incomplete:
                open(os.path.join(d, 'refs-bodies', f'{seq}.incomplete'), 'wb').close()
            with open(os.path.join(d, 'refs-decoded', f'{seq}.rc'), 'w') as f:
                f.write('4\n' if ls is None else '0\n')
            with open(os.path.join(d, 'refs-decoded', f'{seq}.tsv'), 'w') as f:
                f.write('' if ls is None else '\n'.join(ls) + '\n')
        with open(os.path.join(d, 'commits.tsv'), 'w') as f:
            for h, p in self.commits.items():
                p = self.parent_override.get(h, p)
                f.write(f"commit\t{h}\t{p or 'none'}\t7\t1\n")
        chain = self.order
        with open(os.path.join(d, 'log.tsv'), 'w') as f:
            for idx in range(len(chain) - 1, -1, -1):
                p = chain[idx - 1] if idx else None
                f.write(f"commit\t{chain[idx]}\t{p or 'none'}\t{idx + 100}\t1\n")
        c0 = chain[self.c0_index]
        with open(os.path.join(d, 'c0.txt'), 'w') as f:
            f.write(c0 + '\n')
        with open(os.path.join(d, 'k.txt'), 'w') as f:
            f.write(f'{k}\n')
        off = 8 << 20
        for idx, h in enumerate(chain):
            segs = self.segs.get(h, [])
            data = sum(n for _, n in segs) - 4096          # a dead slice in each commit
            runs = [(off + idx * (1 << 20), max(data, 0), 'data')] if data > 0 else []
            lines = [f'extent\t{o}\t{n}\t{kd}' for o, n, kd in runs]
            lines.append(f"parent\t{chain[idx - 1] if idx else 'none'}")
            lines += [f'segment\t{s}\t{n}' for s, n in segs]
            lines += [f'segments\t{len(segs)}\t{sum(n for _, n in segs)}', f'map_data_bytes\t{max(data, 0)}']
            if self.encrypted if self.labelled is None else self.labelled:
                lines.append('segment_bytes\tstored')
            text = self.map_override.get(h, '\n'.join(lines) + '\n')
            rc = 4 if text is None else 0
            with open(os.path.join(d, 'map', f'{h}.tsv'), 'w') as f:
                f.write(text or '')
            with open(os.path.join(d, 'map', f'{h}.rc'), 'w') as f:
                f.write(f'{rc}\n')
            mapb = sum(n for _, n, _ in runs)
            facts = {'commit': h, 'size': 4 << 30, 'data_vdev': 0, 'log_vdev': 1, 'l': mapb // 2,
                     'alloc': 3 << 30, 'map': mapb, 'map_data': mapb, 'label': 0, 'ganged': 0, 'bps': 100,
                     'dvas': 120, 'dvas_nonzil': 110, 'log_vdev_dvas': 4, 'leaks_data': 0, 'leaks_log': 0,
                     'zdb_rc': 0, 'zdb_verdict': '', 'from_bucket': True,
                     'verified': idx in (self.c0_index + 1, self.c0_index + k),
                     'vdev_clause': True, 'vdev_clause_bad': None, 'ctl_logvdev_caught': True,
                     'verify': {'copies': 110, 'bad': 0, 'first_bad': None}, 'ctl_offset': {'copies': 110, 'bad': 97}}
            facts.update(self.facts_override.get(h, {}))
            with open(os.path.join(d, 'facts', f'{h}.json'), 'w') as f:
                import json
                json.dump(facts, f)
        last = {}
        for r in self.lines:
            if r['method'] == 'PUT' and r['outcome'] == 'ok':
                last[r['key']] = r['received']
        with open(os.path.join(d, 'listing.tsv'), 'w') as f:
            for key, size in (self.listing_override or sorted(last.items())):
                f.write(f'{key}\t{size}\n')
        with open(os.path.join(d, 'status-open.txt'), 'w') as f:
            f.write('cuts 10\ncuts_replaced 1\ncuts_abandoned 0\nuploaded 9\n')
        with open(os.path.join(d, 'status-close.txt'), 'w') as f:
            f.write(f'cuts {10 + k + 2}\ncuts_replaced 3\ncuts_abandoned 0\nuploaded {9 + k}\n')
            f.write(f'encryption {int(self.encrypted)}\n')
        if self.lost_phase:
            open(os.path.join(d, 'lost-phase.txt'), 'w').close()
        with open(os.path.join(d, 'info.tsv'), 'w') as f:
            f.write('param_vol_gib\t4\t\n')
        if self.catchup is not None:
            with open(os.path.join(d, 'catchup.txt'), 'w') as f:
                f.write(''.join(f'{a}\t{b}\n' for a, b in self.catchup.items()))
        if self.store is not None:
            with open(os.path.join(d, 'store.txt'), 'w') as f:
                f.write(''.join(f'{a}\t{b}\n' for a, b in self.store.items()))
        if self.backlog_file:
            with open(os.path.join(d, 'backlog.txt'), 'w') as f:
                f.write(f'aged_group\t{self.aged_group}\n')
                for h in (self.backlog if self.backlog is not None else [chain[0]]):
                    f.write(f'backlog\t{h}\n')
        return d


def state_lines(s):
    out = []
    if s['head']:
        out.append(f"ref\thead\t{s['head']}\t{s['gen']}")
    if s.get('snap'):
        out.append(f"ref\tsnap/t\t{s['snap']}\t1")
    if s['row']:
        out.append(f"meta\tskyzfs/cut\t66\trow-{s['row'][:8]}")
    out.append(f"owner\tnode-a:m\t1\t{s['expiry']}")
    return out


def lost_phase(fx, i, retry_late=False, swap=None):
    """After cK: the proxy aborts one segment PUT at half and refuses another; both are retried ok.
    retry_late: the aborted one's retry comes after its cut's swap (a plant). swap: f(fx, h) in place of
    the cut's plain swap."""
    fx.lost_phase = True
    parent = fx.state['head']
    h = hx(i)
    a = fx.segment(i * 10, outcome='aborted', received=SEG_LEN // 2)
    if not retry_late:
        fx.req('PUT', f'{P}seg/{a}', SEG_LEN)
    fx.pending.append((a, SEG_LEN))
    r = fx.segment(i * 10 + 1, outcome='refused')
    fx.req('PUT', f'{P}seg/{r}', SEG_LEN)
    fx.pending.append((r, SEG_LEN))
    fx.commit_object(h, parent)
    fx.segs[h] = list(fx.pending)
    fx.pending = []
    (swap or Fx.swap)(fx, h)
    if retry_late:
        fx.req('PUT', f'{P}seg/{a}', SEG_LEN)


def base(k=3, between=None, lost=True, retry_late=False, swap=None):
    """c0, then K commits with a renewal after each swap, then the lost phase. between: f(fx, i) before
    commit i."""
    fx = Fx()
    fx.commit(1)                              # c0, the first swap (If-None-Match: *)
    fx.renew()
    for i in range(2, k + 2):
        if between:
            between(fx, i)
        fx.commit(i)
        fx.renew()
        fx.get(REFS)
    if lost:
        lost_phase(fx, k + 2, retry_late=retry_late, swap=swap)
    return fx


def refused_swap(fx, h, if_match, status='412'):
    """The swap to h, built on the state before the last change and refused -> its line."""
    fx.refs_put(fx.new_state(head=h), outcome='refused', if_match=if_match)
    fx.lines[-1]['status'] = status
    return fx.lines[-1]


def raced_swap(fx, h, times=1):
    """run 51789966933: a renewal takes the version the swap was built on, the swap is refused 412, and the
    uploader reads again and swaps."""
    for _ in range(times):
        before = fx.etag
        fx.renew()
        refused_swap(fx, h, before)
    fx.swap(h)


def run_fx(fx, k=3):
    d = fx.write(k)
    try:
        run = eff_check.load(d)
        rows, cuts, code = eff_check.judge(run)
        return {r[0]: r for r in rows}, cuts, code, run
    finally:
        shutil.rmtree(d)


def verdicts(rows):
    return {n: r[1] for n, r in rows.items()}


PINS = ('u_segments_match', 'u_listing_match', 'u_total_match', 'map_rules_agree', 'map_within_segments',
        'l_within_map', 'u_one_swap_per_commit', 'l_offsets_verified', 'refs_chain', 'window_same_cuts',
        'l_from_bucket', 'zdb_leak_check', 'u_lost_attributed', 'window_after_catchup', 'catchup_bound_hit',
        'window_clear_of_catchup', 'store_room')
CONTROLS = ('ctl_miscount', 'ctl_oldmap', 'ctl_whole', 'ctl_shift', 'ctl_renewal_in_cut', 'ctl_offset',
            'ctl_logvdev', 'ctl_lost_figure')


class TestBase(unittest.TestCase):
    def test_the_base_fixture_passes_every_pin_and_catches_every_control(self):
        rows, cuts, code, run = run_fx(base())
        v = verdicts(rows)
        for p in PINS:
            self.assertEqual(v[p], 'PASS', rows[p])
        for c in CONTROLS:
            self.assertEqual(v[c], 'CAUGHT', rows[c])
        self.assertEqual(v['ctl_first_refs_swap'], 'NOT APPLICABLE')
        self.assertEqual(v['ctl_seq_base'], 'NOT APPLICABLE')
        self.assertEqual(code, 0)
        self.assertEqual(v['ratio_window'], 'INFO')
        self.assertEqual(v['ratio_seed'], 'NOT MEASURED')
        self.assertEqual(len(cuts), 3)

    def test_the_backlog_is_reported_beside_the_window(self):
        fx = base()
        rows, _, code, _ = run_fx(fx)
        # c0, the catch-up commit: 2 segments, a node, its commit object, its swap.
        per = 2 * SEG_LEN + 4096 + 500 + 300
        self.assertEqual((rows['backlog_u'][1], int(rows['backlog_u'][2])), ('INFO', per))
        self.assertEqual(int(rows['backlog_commits'][2]), 1)
        self.assertEqual(int(rows['backlog_orphan'][2]), 0)
        self.assertEqual(int(rows['u_total'][2]), 3 * per)          # not in the window's U
        self.assertEqual(code, 0)

    def test_the_backlogs_orphans_are_its_own(self):
        def orphan_in_c0(fx):
            fx.req('PUT', f'{P}seg/SB00', 9000)          # a replaced cut's segment, named by no commit
        fx = Fx()
        orphan_in_c0(fx)
        fx.commit(1)
        fx.renew()
        for i in range(2, 5):
            fx.commit(i)
            fx.renew()
        lost_phase(fx, 5)
        rows, _, code, _ = run_fx(fx)
        self.assertEqual(int(rows['backlog_orphan'][2]), 9000)
        self.assertEqual(int(rows['u_orphan'][2]), 0)
        self.assertEqual(code, 0)

    def test_the_backlogs_lost_puts_are_its_own(self):
        def aborted_in_c0(fx):
            fx.req('PUT', f'{P}seg/SB01', 7000, received=3000, outcome='aborted')
        fx = Fx()
        aborted_in_c0(fx)
        fx.commit(1)
        fx.renew()
        for i in range(2, 5):
            fx.commit(i)
            fx.renew()
        lost_phase(fx, 5)
        rows, _, code, _ = run_fx(fx)
        self.assertEqual(int(rows['backlog_lost'][2]), 7000)           # offered bytes, not received
        self.assertEqual(int(rows['backlog_orphan'][2]), 0)
        self.assertEqual(int(rows['u_lost'][2]), 0)
        self.assertEqual(code, 0)

    def test_no_backlog_file_is_the_rigs_error(self):
        fx = base()
        fx.backlog_file = False
        d = fx.write(3)
        try:
            with self.assertRaises(eff_check.RigError):
                eff_check.judge(eff_check.load(d))
        finally:
            shutil.rmtree(d)

    def test_u_orphan_and_ratio_no_lost_are_exact(self):
        # The review of #303: the orphan class switched off passed.
        def orphan_between(fx, i):
            if i == 3:
                fx.req('PUT', f'{P}seg/SORPH', 7000)     # ok, and no commit names it
        rows, _, code, _ = run_fx(base(between=orphan_between))
        self.assertEqual(int(rows['u_orphan'][2]), 7000)
        u, lost, lv = int(rows['u_total'][2]), int(rows['u_lost'][2]), int(rows['l_total'][2])
        self.assertEqual(rows['ratio_no_lost'][2], f'{(u - lost - 7000) / lv:.3f}')
        self.assertEqual(rows['ratio_window'][2], f'{u / lv:.3f}')
        self.assertEqual(code, 0)

    def test_u_counts_offered_bytes_of_an_aborted_put(self):
        # The review of #303: U summed in received bytes passed (Q-1's unit is offered).
        def aborted_between(fx, i):
            if i == 3:
                fx.req('PUT', f'{P}seg/SABRT', 8000, received=4000, outcome='aborted')
        a, _, _, _ = run_fx(base())
        b, _, code, _ = run_fx(base(between=aborted_between))
        self.assertEqual(int(b['u_total'][2]) - int(a['u_total'][2]), 8000)
        self.assertEqual(int(b['u_lost'][2]) - int(a['u_lost'][2]), 8000)
        self.assertEqual(int(b['u_received_total'][2]) - int(a['u_received_total'][2]), 4000)
        self.assertEqual(code, 0)

    def test_u_is_the_cuts_puts_and_the_renewals_are_beside_it(self):
        rows, cuts, _, _ = run_fx(base())
        # Each window commit: 2 segments, a node, a commit object, its swap.
        per = 2 * SEG_LEN + 4096 + 500 + 300
        self.assertEqual(int(rows['u_total'][2]), 3 * per)
        self.assertEqual(int(rows['u_segment'][2]), 3 * 2 * SEG_LEN)
        self.assertEqual(int(rows['u_refs'][2]), 3 * 300)
        self.assertEqual(int(rows['not_a_cut_lease'][2]), 3 * 300)   # the renewal before c1..c3's swaps
        self.assertEqual(int(rows['u_lost'][2]), 0)
        self.assertEqual(int(rows['u_dead_in_commit'][2]), 3 * 4096)
        l_total = int(rows['l_total'][2])
        self.assertAlmostEqual(float(rows['ratio_window'][2]), 3 * per / l_total, places=3)
        self.assertEqual(int(rows['window_cuts'][2]), 5)

    def test_the_window_is_the_k_commits_above_c0(self):
        rows, cuts, _, run = run_fx(base(k=4), k=3)
        self.assertEqual([c[0] for c in cuts], [hx(2), hx(3), hx(4)])
        self.assertEqual(verdicts(rows)['window_same_cuts'], 'PASS')

    def test_too_few_commits_is_the_rigs_error(self):
        fx = base()
        d = fx.write(9)
        try:
            with self.assertRaises(eff_check.RigError):
                eff_check.judge(eff_check.load(d))
        finally:
            shutil.rmtree(d)


class TestRefsRaces(unittest.TestCase):
    """B1's and B2's fixtures (plan §8)."""

    def test_a_renewal_between_the_commit_put_and_its_swap(self):
        fx = Fx()
        fx.commit(1)
        fx.renew()
        fx.commit(2, renew_between=True)
        fx.commit(3)
        fx.renew()
        fx.commit(4, renew_between=True)
        fx.renew()
        lost_phase(fx, 5)
        rows, _, code, _ = run_fx(fx)
        v = verdicts(rows)
        self.assertEqual(v['u_one_swap_per_commit'], 'PASS', rows['u_one_swap_per_commit'])
        self.assertEqual(v['ctl_first_refs_swap'], 'CAUGHT', rows['ctl_first_refs_swap'])
        self.assertEqual(code, 0)

    def test_a_refused_swap_then_its_retry(self):
        # The swap of 3 is built on the state before a renewal that won:
        # refused, and the uploader tries again on the new state.
        fx = Fx()
        fx.commit(1)
        fx.renew()
        for i in (2, 3, 4):
            if i == 3:
                for k in range(2):
                    fx.segment(i * 10 + k)
                h = hx(i)
                fx.commit_object(h, fx.state['head'])
                fx.segs[h] = list(fx.pending)
                fx.pending = []
                before = fx.etag
                fx.renew()                                   # the keeper wins
                fx.refs_put(fx.new_state(head=h), outcome='refused', if_match=before)
                fx.swap(h)                                   # the retry, on the renewal's body
            else:
                fx.commit(i)
            fx.renew()
        lost_phase(fx, 5)
        rows, cuts, code, _ = run_fx(fx)
        v = verdicts(rows)
        self.assertEqual(v['u_one_swap_per_commit'], 'PASS', rows['u_one_swap_per_commit'])
        self.assertEqual(code, 0)
        self.assertEqual(int(rows['u_lost'][2]), 300)        # the refused swap, in U as lost
        self.assertEqual(v['ctl_seq_base'], 'NOT APPLICABLE')

    def reverse_race(self):
        """The swap of 3 wins; a renewal built on the state before it is refused."""
        fx = Fx()
        fx.commit(1)
        fx.renew()
        for i in (2, 3, 4):
            if i == 3:
                before, base_state = fx.etag, fx.state
                fx.commit(i)
                fx.refs_put(fx.new_state(base=base_state), outcome='refused', if_match=before)
            else:
                fx.commit(i)
            fx.renew()
        lost_phase(fx, 5)
        return fx

    def test_the_reverse_race_a_renewal_refused_after_the_swap_won(self):
        rows, _, code, run = run_fx(self.reverse_race())
        v = verdicts(rows)
        self.assertEqual(v['u_one_swap_per_commit'], 'PASS', rows['u_one_swap_per_commit'])
        self.assertEqual(v['ctl_seq_base'], 'CAUGHT', rows['ctl_seq_base'])
        self.assertEqual(int(rows['u_lost'][2]), 0)          # the refused renewal is the lease's, not in U
        self.assertEqual(int(rows['not_a_cut_lease'][2]), 4 * 300)
        self.assertEqual(code, 0)

    def test_plant_the_old_rule_classifies_the_reverse_race_as_a_swap_backwards(self):
        fx = self.reverse_race()
        d = fx.write(3)
        try:
            run = eff_check.load(d)
            cls = eff_check.classify(run, base_rule='seq')
            refused = [r for r in eff_check.refs_puts(run) if r['outcome'] == 'refused']
            c = cls[refused[0]['seq']]
            self.assertEqual((c['kind'], c['base_head'], c['new_head']), ('swap', hx(3), hx(2)))
        finally:
            shutil.rmtree(d)

    def test_an_if_match_that_names_no_ok_put_is_the_rigs_error(self):
        fx = base()
        fx.renew(if_match='"nowhere"')
        d = fx.write(3)
        try:
            with self.assertRaises(eff_check.RigError):
                eff_check.judge(eff_check.load(d))
            self.assertEqual(eff_check.main(['judge', d]), 2)
        finally:
            shutil.rmtree(d)

    def test_two_ok_refs_puts_swapped_in_seq_fail_refs_chain_alone(self):
        fx = base()
        # The swap of c2 and the renewal right after it change places.
        refs = [r for r in fx.lines if r['key'] == REFS and r['method'] == 'PUT']
        sw = next(r for r in refs if fx.bodies[r['seq']][0].startswith(f'ref\thead\t{hx(2)}'))
        rn = next(r for r in refs if r['seq'] == sw['seq'] + 1)
        a, b = sw['seq'], rn['seq']
        fx.bodies[a], fx.bodies[b] = fx.bodies[b], fx.bodies[a]
        sw['seq'], rn['seq'] = b, a
        fx.lines.sort(key=lambda r: r['seq'])
        rows, _, code, _ = run_fx(fx)
        v = verdicts(rows)
        self.assertEqual(v['refs_chain'], 'FAIL')
        self.assertEqual(code, 1)
        for p in PINS:
            if p != 'refs_chain':
                self.assertEqual(v[p], 'PASS', rows[p])

    def test_an_aborted_refs_put_is_unclassifiable_and_in_u_as_lost(self):
        def aborted(fx, i):
            if i == 3:
                fx.refs_put(fx.new_state(), outcome='aborted', incomplete=True)
        rows, _, code, _ = run_fx(base(between=aborted))
        v = verdicts(rows)
        self.assertEqual(rows['refs_unclassifiable'][2], '1 300')
        self.assertEqual(int(rows['u_lost'][2]), 300)
        self.assertEqual(v['u_one_swap_per_commit'], 'PASS')
        self.assertEqual(code, 0)

    def orphan(self):
        """A's commit PUT ok, its swap refused (a renewal won), then B on the same parent."""
        fx = Fx()
        fx.commit(1)
        fx.renew()
        fx.commit(2)
        fx.renew()
        a = hx(0x0a)
        fx.segment(30)
        fx.commit_object(a, fx.state['head'])
        before = fx.etag
        fx.renew()
        fx.refs_put(fx.new_state(head=a), outcome='refused', if_match=before)
        fx.commit(3)                                     # B: names A's segment and its own
        fx.renew()
        fx.commit(4)
        fx.renew()
        lost_phase(fx, 5)
        return fx, a

    def test_an_orphan_commit_before_a_failed_swap_and_its_retry(self):
        fx, a = self.orphan()
        rows, _, code, _ = run_fx(fx)
        v = verdicts(rows)
        self.assertEqual(v['window_same_cuts'], 'PASS', rows['window_same_cuts'])
        self.assertEqual(v['u_one_swap_per_commit'], 'PASS', rows['u_one_swap_per_commit'])
        self.assertEqual(int(rows['orphan_commits'][2]), 1)
        self.assertEqual(int(rows['u_lost'][2]), 500 + 300)  # A's commit object and its refused swap
        self.assertEqual(code, 0)

    def test_plant_the_orphans_parent_looked_up_in_log(self):
        fx, a = self.orphan()
        d = fx.write(3)
        try:
            run = eff_check.load(d)
            window = eff_check.window_of(run)
            run['window_set'] = set(window)
            cls = eff_check.classify(run)
            run['cls'] = cls
            swaps = eff_check.swaps_of(run, cls)
            per, _ = eff_check.attribute(run, cls, swaps, window)
            charged = [r for h in window for r in per[h]]
            ok, _ = eff_check.pin_one_swap(run, cls, swaps, window, charged)
            self.assertTrue(ok)
            from_log = {c[0]: c[1] for c in run['log']}
            ok, detail = eff_check.pin_one_swap(run, cls, swaps, window, charged, parents=from_log)
            self.assertFalse(ok)
            self.assertIn(a[:16], detail)
        finally:
            shutil.rmtree(d)

    def test_a_publish_is_the_rigs_error_here(self):
        def publish(fx, i):
            if i == 3:
                st = fx.new_state(owner=False)
                st['snap'] = hx(2)
                fx.refs_put(st)
        fx = base(between=publish)
        d = fx.write(3)
        try:
            with self.assertRaises(eff_check.RigError):
                eff_check.judge(eff_check.load(d))
        finally:
            shutil.rmtree(d)

    def test_diff_class(self):
        b = {'refs': {'head': ('h1', 1)}, 'pins': frozenset(), 'meta': {'skyzfs/cut': (1, 'a')},
             'owner': ('x', '1', '5')}

        def w(**k):
            s = {'refs': dict(b['refs']), 'pins': b['pins'], 'meta': dict(b['meta']), 'owner': b['owner']}
            s.update(k)
            return s
        self.assertEqual(eff_check.diff_class(b, w(refs={'head': ('h2', 2)}, meta={'skyzfs/cut': (1, 'b')}))[0],
                         'swap')
        self.assertEqual(eff_check.diff_class(b, w(owner=('x', '1', '6')))[0], 'lease')
        self.assertEqual(eff_check.diff_class(b, w(refs={'head': ('h1', 1), 'snap/t': ('h1', 1)}))[0], 'publish')
        self.assertEqual(eff_check.diff_class(b, w(meta={'skyzfs/cut': (1, 'a'), 'skyzfs/pin/t': (1, 'c')}))[0],
                         'publish')
        self.assertEqual(eff_check.diff_class(b, w())[0], 'unclassified')            # no change
        self.assertEqual(eff_check.diff_class(b, w(refs={'head': ('h2', 2), 'snap/t': ('h1', 1)}))[0],
                         'unclassified')                                              # head with a publish
        self.assertEqual(eff_check.diff_class(b, w(meta={'skyzfs/cut': (1, 'z')}))[0], 'unclassified')
        self.assertEqual(eff_check.diff_class(b, w(refs={'head': ('h1', 1), 'other': ('h', 1)}))[0],
                         'unclassified')


def hit_fx(**over):
    """A run whose window never opened: the catch-up bound hit at 1800 s, head's group 460 not past 462."""
    fx = base(lost=False)
    notes = over.get('notes', [])
    fx.catchup = {'state': 'bound_hit', 'head_group': 460, 'aged_group': 462, 'seconds': 1801, 'limit': 1800,
                  'put_lines': len(fx.lines), 'proxy_notes': len(notes)}   # the notes written by the bound
    fx.catchup.update(over.pop('catchup', {}))
    fx.hit_status = {'cuts': 1654, 'uploaded': 6, 'cuts_replaced': 1582, 'cuts_abandoned': 64,
                     'upload_cuts_lost': 64, 'upload_errors': 0, 'upload_state': 'reading'}
    fx.hit_status.update(over.pop('status', {}))
    fx.hit_notes = over.pop('notes', [])
    return fx


def judge_hit(fx):
    """-> (exit code of main, rows by name, summary text)."""
    d = fx.write(3)
    try:
        with open(os.path.join(d, 'status-close.txt'), 'w') as f:
            f.write(''.join(f'{a} {b}\n' for a, b in fx.hit_status.items() if b is not None))
        with open(os.path.join(d, 'put-count.log'), 'w') as f:
            f.write(''.join(f'{n}\t{t}\n' for n, t in fx.hit_notes))
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            code = eff_check.main(['judge', d])
        rows = {}
        if os.path.exists(os.path.join(d, 'results.tsv')):
            for ln in read_rows(os.path.join(d, 'results.tsv')):
                rows[ln[0]] = ln
        with open(os.path.join(d, 'summary.md')) as f:
            return code, rows, f.read()
    finally:
        shutil.rmtree(d)


def read_rows(path):
    with open(path) as f:
        return [ln.rstrip('\n').split('\t') for ln in f if ln.strip()]


def bound_now(fx, partial=True):
    """`eff_check.py bound DIR` at the moment of the bound: no total line yet, maybe a half-written line."""
    d = fx.write(3)
    try:
        with open(os.path.join(d, 'put-log.tsv')) as f:
            lines = [ln for ln in f if not ln.startswith('total')]
        with open(os.path.join(d, 'put-log.tsv'), 'w') as f:
            f.write(''.join(lines) + ('99999\t1\t2\tPUT\tskynbd/v1/V/seg/S' if partial else ''))
        with open(os.path.join(d, 'status-close.txt'), 'w') as f:
            f.write(''.join(f'{a} {b}\n' for a, b in fx.hit_status.items() if b is not None))
        with open(os.path.join(d, 'put-count.log'), 'w') as f:
            f.write(''.join(f'{n}\t{t}\n' for n, t in fx.hit_notes))
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            code = eff_check.main(['bound', d])
        summary = ''
        if os.path.exists(os.path.join(d, 'summary.md')):
            with open(os.path.join(d, 'summary.md')) as f:
                summary = f.read()
        return code, out.getvalue(), summary
    finally:
        shutil.rmtree(d)


class TestCatchupBound(unittest.TestCase):
    """The lead's ruling on #303: the catch-up bound hit is NOT MEASURED, exit 0, when it is the only cause."""

    def test_the_bound_hit_with_all_else_clean_is_not_measured_and_exit_0(self):
        code, rows, summary = judge_hit(hit_fx())
        self.assertEqual(code, 0)
        self.assertEqual(rows['catchup_bound_hit'][1], 'HIT')
        self.assertEqual(rows['ratio_window'][1], 'NOT MEASURED')
        self.assertIn('uploader did not catch up within 30 min', rows['ratio_window'][3])
        for word in ('head group 460', 'G 462', 'segment PUTs', 'uploaded 6', 'cuts_replaced 1582',
                     'cuts_abandoned 64', 'upload_errors 0', 'proxy faults 0'):
            self.assertIn(word, rows['ratio_window'][3])
        self.assertEqual((rows['u_total_match'][1], rows['refs_chain'][1]), ('PASS', 'PASS'))
        self.assertIn('NOT MEASURED (uploader did not catch up within 30 min)', summary)
        self.assertNotIn('| FAIL |', summary)

    def test_the_bound_hit_with_u_total_disagreeing_is_exit_1(self):
        # exit 0 at the bound needs every readable pin to pass: the proxy's total is one of them.
        fx = hit_fx()
        fx.total_delta = 1
        code, rows, summary = judge_hit(fx)
        self.assertEqual(rows['u_total_match'][1], 'FAIL')
        self.assertEqual(rows['refs_chain'][1], 'PASS')
        self.assertEqual(code, 1)

    def test_the_bound_hit_with_the_refs_chain_broken_is_exit_1(self):
        # ... and so is the refs chain: an ok refs PUT whose If-Match is not its predecessor's ETag.
        fx = hit_fx()
        oks = [r for r in fx.lines if r['key'] == REFS and r['method'] == 'PUT' and r['outcome'] == 'ok']
        oks[3]['if_match'] = '"0123456789abcdef0123456789abcdef"'
        code, rows, summary = judge_hit(fx)
        self.assertEqual(rows['refs_chain'][1], 'FAIL')
        self.assertEqual(rows['u_total_match'][1], 'PASS')
        self.assertEqual(code, 1)

    def test_the_bound_hit_with_an_upload_error_is_the_rigs_error(self):
        code, _, summary = judge_hit(hit_fx(status={'upload_errors': 2}))
        self.assertEqual(code, 2)
        self.assertIn('upload_errors 2', summary)
        self.assertIn('catch-up bound hit, with upload errors', summary)

    def test_at_the_bound_upload_errors_end_the_run_at_once_naming_the_bound_and_the_error(self):
        # Run 49671923224 (arm, autotrim on): upload_errors 7 under backoff, and the run ended 10 min
        # later as "the generator ended with 124", hiding the bound and the errors.
        err = 'object storage: store: backend error: put: service error'
        fx = hit_fx(catchup={'head_group': 30, 'aged_group': 451},
                    status={'upload_errors': 7, 'upload_state': 'backoff', 'upload_last_error': err})
        seg = next(r for r in fx.lines if '/seg/' in r['key'])
        seg['outcome'], seg['status'] = 'refused', '507'
        code, said, summary = bound_now(fx)
        self.assertEqual(code, 2)
        for text in (said, summary):
            self.assertIn('catch-up bound hit, with upload errors', text)
            for word in ('upload_errors 7', 'head group 30 vs G 451', 'upload_state backoff', err,
                         'refused PUTs by status: 507 x1'):
                self.assertIn(word, text)
            self.assertNotIn('generator', text)
        self.assertIn('| catchup_bound_hit | HIT |', summary)

    def test_at_the_bound_a_proxy_fault_ends_the_run_at_once(self):
        code, said, _ = bound_now(hit_fx(notes=[(5, 'seq 40: aborted in the answer: the upstream closed')]))
        self.assertEqual(code, 2)
        self.assertIn('catch-up bound hit, with proxy faults', said)

    def test_at_the_bound_a_missing_counter_ends_the_run_at_once(self):
        code, said, _ = bound_now(hit_fx(status={'upload_errors': None}))
        self.assertEqual(code, 2)
        self.assertIn('catch-up bound hit, with counters missing: upload_errors', said)

    def test_at_the_bound_a_clean_cause_goes_on(self):
        code, said, summary = bound_now(hit_fx())
        self.assertEqual(code, 0)
        self.assertIn('catch-up bound hit:', said)
        self.assertEqual(summary, '')            # the judge writes it once the daemon has stopped

    def test_the_bound_hit_with_a_proxy_fault_is_the_rigs_error(self):
        code, _, summary = judge_hit(hit_fx(notes=[(5, 'seq 40: aborted in the answer: the upstream closed')]))
        self.assertEqual(code, 2)
        self.assertIn('proxy', summary)

    def test_puts_after_the_bound_are_not_counted_at_it(self):
        # The proxy goes on while the load and the daemon stop: the counts at the bound are the PUT log's
        # lines up to put_lines, not what came after.
        fx = hit_fx()
        n = len([r for r in fx.lines if r['method'] == 'PUT' and '/seg/' in r['key']])
        fx.req('PUT', f'{P}seg/SAFTER', 8000, outcome='refused', status='507')
        code, rows, _ = judge_hit(fx)
        self.assertEqual(code, 0)
        self.assertIn('refused PUTs by status: none', rows['ratio_window'][3])
        self.assertIn(f'{n} segment PUTs', rows['ratio_window'][3])
        self.assertEqual(int(rows['segment_puts_at_bound'][2]), n)

    def test_a_proxy_note_after_the_bound_is_not_a_cause(self):
        fx = hit_fx(notes=[(5, 'seq 400: aborted in the request: the proxy stopping')])
        fx.catchup['proxy_notes'] = 0                    # none had been written at the bound
        code, rows, _ = judge_hit(fx)
        self.assertEqual(code, 0)

    def test_the_bound_hit_with_a_missing_counter_is_the_rigs_error(self):
        code, _, summary = judge_hit(hit_fx(status={'cuts_abandoned': None}))
        self.assertEqual(code, 2)
        self.assertIn('cuts_abandoned', summary)

    def test_plant_a_bound_claimed_before_its_limit_fails_the_pin(self):
        code, rows, _ = judge_hit(hit_fx(catchup={'seconds': 600}))
        self.assertEqual((rows['catchup_bound_hit'][1], code), ('FAIL', 1))

    def test_plant_a_bound_claimed_with_head_past_g_fails_the_pin(self):
        code, rows, _ = judge_hit(hit_fx(catchup={'head_group': 463}))
        self.assertEqual((rows['catchup_bound_hit'][1], code), ('FAIL', 1))

    def test_a_window_that_opened_has_the_line_pass_and_its_ratio_judged(self):
        rows, _, code, _ = run_fx(base())
        self.assertEqual(rows['catchup_bound_hit'][1], 'PASS')
        self.assertEqual(rows['ratio_window'][1], 'INFO')
        self.assertNotEqual(rows['ratio_window'][2], '')
        self.assertEqual(code, 0)

    def test_plant_an_opening_claimed_with_head_not_past_g_fails_the_pin(self):
        fx = base()
        fx.catchup['head_group'] = 99
        rows, _, code, _ = run_fx(fx)
        self.assertEqual((rows['catchup_bound_hit'][1], code), ('FAIL', 1))

    def test_no_catchup_file_is_the_rigs_error(self):
        fx = base()
        fx.catchup = None
        d = fx.write(3)
        try:
            with self.assertRaises(eff_check.RigError):
                eff_check.judge(eff_check.load(d))
        finally:
            shutil.rmtree(d)


class TestSeed(unittest.TestCase):
    def test_the_seed_is_u_over_l_of_its_commit(self):
        fx = base()
        fx.renew()
        seed = fx.commit(9, segs=4)
        d = fx.write(3)
        try:
            import json
            with open(os.path.join(d, 'seed.txt'), 'w') as f:
                f.write(f'seed {seed}\n')
            with open(os.path.join(d, 'facts', f'{seed}.json'), 'w') as f:
                json.dump({'l': 1000}, f)
            rows, _, code = eff_check.judge(eff_check.load(d))
            r = {x[0]: x for x in rows}
            self.assertEqual(r['ratio_seed'][1], 'INFO')
            self.assertAlmostEqual(float(r['ratio_seed'][2]), (4 * SEG_LEN + 4096 + 500 + 300) / 1000, places=3)
            with open(os.path.join(d, 'seed.txt'), 'w') as f:
                f.write('none the serve did not say a new state\n')
            r = {x[0]: x for x in eff_check.judge(eff_check.load(d))[0]}
            self.assertEqual(r['ratio_seed'][1:], ('NOT MEASURED', '', 'the serve did not say a new state'))
            self.assertEqual(eff_check.main(['window', d]), 0)
        finally:
            shutil.rmtree(d)


class TestPlantedPins(unittest.TestCase):
    """A planted fault per pin: each must FAIL it."""

    def fails(self, fx, pin, words='', k=3):
        rows, _, code, _ = run_fx(fx, k)
        self.assertEqual(rows[pin][1], 'FAIL', rows[pin])
        self.assertIn(words, rows[pin][3])
        self.assertEqual(code, 1)
        return rows

    def test_u_segments_match(self):
        fx = base()
        seg = next(r for r in fx.lines if 'seg/S0020' in r['key'])
        seg['received'] -= 1
        self.fails(fx, 'u_segments_match')

    def test_u_listing_match(self):
        fx = base()
        fx.write(3)
        last = {}
        for r in fx.lines:
            if r['method'] == 'PUT' and r['outcome'] == 'ok':
                last[r['key']] = r['received']
        lst = sorted(last.items())
        lst[0] = (lst[0][0], lst[0][1] + 8)
        fx.listing_override = lst
        self.fails(fx, 'u_listing_match')
        fx.listing_override = sorted(last.items()) + [(f'{P}seg/NOPUT', 10)]
        self.fails(fx, 'u_listing_match')

    def test_u_total_match(self):
        fx = base()
        fx.total_delta = 1
        self.fails(fx, 'u_total_match')

    def test_map_rules_agree(self):
        fx = base()
        fx.map_override[hx(3)] = None
        self.fails(fx, 'map_rules_agree')

    def test_map_within_segments(self):
        fx = base()
        fx.map_override[hx(3)] = (f'extent\t0\t{3 * SEG_LEN}\tdata\nparent\t{hx(2)}\nsegment\tS0030\t{SEG_LEN}\n'
                                  f'segment\tS0031\t{SEG_LEN}\nsegments\t2\t{2 * SEG_LEN}\n'
                                  f'map_data_bytes\t{3 * SEG_LEN}\n')
        self.fails(fx, 'map_within_segments')

    def test_l_within_map(self):
        fx = base()
        fx.facts_override[hx(2)] = {'l': 10 << 30}
        self.fails(fx, 'l_within_map')

    def test_u_one_swap_per_commit(self):
        def nothing(fx, i):
            if i == 3:
                fx.refs_put(dict(fx.state))          # a refs PUT that changes nothing: unclassified
        self.fails(base(between=nothing), 'u_one_swap_per_commit')

    def test_l_offsets_verified_by_the_checksum(self):
        fx = base()
        fx.facts_override[hx(2)] = {'verify': {'copies': 110, 'bad': 3, 'first_bad': None}}
        self.fails(fx, 'l_offsets_verified')

    def test_l_offsets_verified_by_the_vdev(self):
        fx = base()
        fx.facts_override[hx(3)] = {'vdev_clause': False, 'vdev_clause_bad': 1}
        self.fails(fx, 'l_offsets_verified')

    def test_l_offsets_verified_by_the_counts(self):
        fx = base()
        fx.facts_override[hx(2)] = {'verify': {'copies': 100, 'bad': 0, 'first_bad': None}}
        self.fails(fx, 'l_offsets_verified')

    def test_window_same_cuts(self):
        fx = base()
        # c3's commit object PUT after its swap.
        line = next(r for r in fx.lines if r['key'] == f'{P}commit/{hx(3)}')
        line['outcome'], line['status'] = 'refused', '500'
        fx.req('PUT', f'{P}commit/{hx(3)}', 500)
        self.fails(fx, 'window_same_cuts')

    def test_l_from_bucket(self):
        fx = base()
        fx.facts_override[hx(4)] = {'from_bucket': False}
        self.fails(fx, 'l_from_bucket')

    def test_zdb_leak_check(self):
        fx = base()
        fx.facts_override[hx(2)] = {'zdb_verdict': 'zdb reports 2 leaks on the data vdev'}
        self.fails(fx, 'zdb_leak_check')

    def test_u_lost_attributed(self):
        fx = base()
        retry = [r for r in fx.lines if r['key'] == f'{P}seg/S0050' and r['outcome'] == 'ok']
        retry[0]['outcome'], retry[0]['status'] = 'refused', '500'
        self.fails(fx, 'u_lost_attributed')

    def test_window_after_catchup(self):
        # c0 not past the aging's last group: the window would hold the backlog.
        fx = base()
        fx.aged_group = 101
        self.fails(fx, 'window_after_catchup')

    def test_u_lost_attributed_the_abort_is_at_half_the_body(self):
        # The review of #303: an abort after 1 byte passed.
        fx = base()
        ab = next(r for r in fx.lines if r['key'] == f'{P}seg/S0050' and r['outcome'] == 'aborted')
        ab['received'] = 1
        self.fails(fx, 'u_lost_attributed')

    def test_u_lost_attributed_the_retry_is_before_its_cuts_swap(self):
        # The review of #303: a retry after the cut was published passed.
        self.fails(base(retry_late=True), 'u_lost_attributed')

    # ---- the swaps refused 412 behind a renewal (run 51789966933, plan §8)
    def test_u_lost_attributed_a_swap_refused_behind_a_renewal_is_expected(self):
        for times in (1, 2):
            rows, _, code, _ = run_fx(base(swap=lambda fx, h: raced_swap(fx, h, times)))
            r = rows['u_lost_attributed']
            self.assertEqual(r[1], 'PASS', r)
            self.assertIn(f'swaps refused 412 behind a lease renewal: {times}, {times * 300} bytes', r[3])
            self.assertEqual(rows['lost_swaps_refused'][1:3], ('INFO', f'{times} {times * 300}'))
            self.assertEqual(rows['ctl_lost_figure'][1], 'CAUGHT', rows['ctl_lost_figure'])
            self.assertEqual(code, 0)

    def test_u_lost_attributed_no_refused_swap_is_printed_as_none(self):
        rows, _, _, _ = run_fx(base())
        self.assertIn('swaps refused 412 behind a lease renewal: 0, 0 bytes', rows['u_lost_attributed'][3])
        self.assertEqual(rows['lost_swaps_refused'][2], '0 0')

    def test_u_lost_attributed_the_renewal_may_arrive_after_the_swap_it_beats(self):
        # seq is given when a request's head is read: the two overlap, and the later one can win.
        def swap(fx, h, overlap):
            before = fx.etag
            r = refused_swap(fx, h, before)
            fx.renew(if_match=before)
            if overlap:
                r['ns_end'] = r['seq'] * 10 + 7
            fx.swap(h)
        rows, _, code, _ = run_fx(base(swap=lambda fx, h: swap(fx, h, True)))
        self.assertEqual((rows['u_lost_attributed'][1], code), ('PASS', 0), rows['u_lost_attributed'])
        # A renewal that began once the refusal had been answered did not cause it.
        self.fails(base(swap=lambda fx, h: swap(fx, h, False)), 'u_lost_attributed', 'no ok renewal')

    def test_u_lost_attributed_a_412_with_no_renewal_fails(self):
        def swap(fx, h):
            refused_swap(fx, h, fx.etag)
            fx.swap(h)
        self.fails(base(swap=swap), 'u_lost_attributed', 'no ok renewal')

    def test_u_lost_attributed_a_412_behind_a_swap_fails(self):
        # The same swap sent twice at once: what took the version is the swap itself, not a renewal.
        def swap(fx, h):
            r = refused_swap(fx, h, fx.etag)
            r['ns_end'] = r['seq'] * 10 + 7
            fx.swap(h)
        self.fails(base(swap=swap), 'u_lost_attributed', 'no ok renewal')

    def test_u_lost_attributed_a_412_beside_a_refused_renewal_fails(self):
        # The renewal took nothing: it was refused as the swap was.
        def swap(fx, h):
            fx.renew(outcome='refused')
            refused_swap(fx, h, fx.etag)
            fx.swap(h)
        self.fails(base(swap=swap), 'u_lost_attributed', 'no ok renewal')

    def test_u_lost_attributed_one_renewal_accounts_for_one_refusal(self):
        def swap(fx, h):
            before = fx.etag
            fx.renew()
            refused_swap(fx, h, before)
            refused_swap(fx, h, before)
            fx.swap(h)
        self.fails(base(swap=swap), 'u_lost_attributed', 'no ok renewal')

    def test_u_lost_attributed_a_412_with_no_retry_fails(self):
        # The refused swap's commit never lands: the cut commits under another hash.
        def swap(fx, h):
            a = hx(0xaa)
            fx.commit_object(a, fx.state['head'])
            before = fx.etag
            fx.renew()
            refused_swap(fx, a, before)
            fx.swap(h)
        self.fails(base(swap=swap), 'u_lost_attributed', 'no ok retry')

    def test_u_lost_attributed_a_retry_of_another_row_fails(self):
        def swap(fx, h):
            before = fx.etag
            fx.renew()
            refused_swap(fx, h, before)
            fx.refs_put(fx.new_state(head=h, row=hx(0xbb)))
            fx.order.append(h)
        self.fails(base(swap=swap), 'u_lost_attributed', 'no ok retry')

    def test_u_lost_attributed_a_race_whose_lease_is_not_one_holders_fails(self):
        released = 'owner\tnode-a:m\t1\t0'
        for line in ('owner\tnode-b:m\t1\t5000', 'owner\tnode-a:m\t2\t5000', 'owner\tnone', released):
            for back in (0, 2) if line != released else (2,):       # the retry; the renewal that won
                def swap(fx, h):
                    raced_swap(fx, h)
                    seq = max(fx.bodies) - back
                    fx.bodies[seq] = fx.bodies[seq][:-1] + [line]
                self.fails(base(swap=swap), 'u_lost_attributed', "not one holder's at one epoch")

    def test_u_lost_attributed_a_swap_refused_with_another_status_fails(self):
        for status in ('503', '500', '409'):
            def swap(fx, h):
                before = fx.etag
                fx.renew()
                refused_swap(fx, h, before, status=status)
                fx.swap(h)
            self.fails(base(swap=swap), 'u_lost_attributed', f'refused {status}')

    def test_u_lost_attributed_an_aborted_swap_fails(self):
        def swap(fx, h):
            before = fx.etag
            fx.renew()
            refused_swap(fx, h, before, status='-')['outcome'] = 'aborted'
            fx.swap(h)
        self.fails(base(swap=swap), 'u_lost_attributed', 'aborted')

    def test_u_lost_attributed_a_412_of_another_class_fails(self):
        def other(put):
            def swap(fx, h):
                before = fx.etag
                fx.renew()
                put(fx, h, before)
                fx.swap(h)
            return swap
        # A commit object refused 412, a swap to a commit never PUT (unclassified), a body cut short.
        self.fails(base(swap=other(lambda fx, h, b: fx.req('PUT', f'{P}commit/{h}', 500, outcome='refused'))),
                   'u_lost_attributed', 'not a swap')
        self.fails(base(swap=other(lambda fx, h, b: refused_swap(fx, hx(0xcc), b))), 'u_lost_attributed', 'not a swap')
        self.fails(base(swap=other(lambda fx, h, b: fx.refs_put(fx.new_state(head=h), outcome='refused', if_match=b,
                                                                incomplete=True))),
                   'u_lost_attributed', 'not a swap')

    def test_u_lost_attributed_a_refused_renewal_is_the_leases(self):
        def swap(fx, h):
            before, state = fx.etag, fx.state
            fx.swap(h)
            fx.refs_put(fx.new_state(base=state), outcome='refused', if_match=before)
        rows, _, code, _ = run_fx(base(swap=swap))
        self.assertEqual((rows['u_lost_attributed'][1], rows['lost_swaps_refused'][2], code), ('PASS', '0 0', 0))

    def two_cuts(self, late):
        """The abort in cut 5, the 503 in cut 6; late: a swap to 5 refused behind a renewal, and arriving
        again after 5 had landed, so in cut 6."""
        fx = base(lost=False)
        fx.lost_phase = True
        for i, outcome, received in ((5, 'aborted', SEG_LEN // 2), (6, 'refused', None)):
            h = hx(i)
            sid = fx.segment(i * 10, outcome=outcome, received=received)
            fx.req('PUT', f'{P}seg/{sid}', SEG_LEN)
            fx.segs[h] = [(sid, SEG_LEN)]
            fx.commit_object(h, fx.state['head'])
            before = fx.etag
            fx.renew()
            if i == 6 and late:
                refused_swap(fx, hx(5), late_before)
            fx.swap(h)
            late_before = before
        return fx

    def test_u_lost_attributed_a_swap_of_another_cut_fails(self):
        rows, _, code, _ = run_fx(self.two_cuts(False))
        self.assertEqual((rows['u_lost_attributed'][1], code), ('PASS', 0), rows['u_lost_attributed'])
        self.fails(self.two_cuts(True), 'u_lost_attributed', 'no ok retry')

    def test_u_lost_attributed_a_wrong_figure_fails(self):
        d = base(swap=raced_swap).write(3)
        try:
            run = eff_check.load(d)
            cls = eff_check.classify(run)
            swaps, window = eff_check.swaps_of(run, cls), eff_check.window_of(run)
            ok, _, seen = eff_check.pin_lost(run, cls, swaps, window)
            self.assertTrue(ok)
            self.assertEqual(seen['figures'], {hx(5): 2 * SEG_LEN + 300})
            # The refused swap left out, a figure too high, one byte off.
            for d_ in (-300, 300, -1, 1):
                ok, detail, _ = eff_check.pin_lost(run, cls, swaps, window, {hx(5): 2 * SEG_LEN + 300 + d_})
                self.assertFalse(ok, d_)
                self.assertIn(f'is charged {2 * SEG_LEN + 300 + d_} lost bytes', detail)
        finally:
            shutil.rmtree(d)

    def test_ctl_lost_figure_is_missed_by_a_pin_that_takes_any_figure(self):
        keep = eff_check.pin_lost
        try:
            def blind(run, cls, swaps, window, figure=None):
                return (True,) + keep(run, cls, swaps, window)[1:]
            eff_check.pin_lost = blind
            rows, _, code, _ = run_fx(base(swap=raced_swap))
        finally:
            eff_check.pin_lost = keep
        self.assertEqual((rows['ctl_lost_figure'][1], code), ('MISSED', 1))

    def test_ctl_lost_figure_is_missed_by_a_pin_that_takes_any_refused_put(self):
        # A pin that takes every 412 as expected catches a wrong figure, and not the refused commit object.
        keep = eff_check.refused_swaps
        try:
            eff_check.refused_swaps = lambda run, cls, swaps, h, bad: ([r for r in bad if r['status'] == '412'], [])
            rows, _, code, _ = run_fx(base(swap=raced_swap))
        finally:
            eff_check.refused_swaps = keep
        self.assertEqual((rows['ctl_lost_figure'][1], code), ('MISSED', 1))

    def test_ctl_lost_figure_says_nothing_where_the_pin_fails(self):
        rows, _, code, _ = run_fx(base(retry_late=True))
        self.assertEqual((rows['ctl_lost_figure'][1], code), ('NOT APPLICABLE', 1))

    def test_no_lost_phase_is_the_rigs_error(self):
        fx = base(lost=False)
        d = fx.write(3)
        try:
            with self.assertRaises(eff_check.RigError):
                eff_check.judge(eff_check.load(d))
        finally:
            shutil.rmtree(d)

    def test_a_segment_put_after_its_commit_is_the_rigs_error(self):
        fx = base()
        fx.req('PUT', f'{P}seg/S0030', SEG_LEN)
        fx.renew()
        d = fx.write(3)
        try:
            with self.assertRaises(eff_check.RigError):
                eff_check.judge(eff_check.load(d))
        finally:
            shutil.rmtree(d)

    def test_a_ratio_limit_turns_ratio_window_into_a_verdict(self):
        keep = eff_check.RATIO_LIMIT
        try:
            eff_check.RATIO_LIMIT = 1.5
            rows, _, code, _ = run_fx(base())
            self.assertEqual(rows['ratio_window'][1], 'FAIL')     # the fixture's L is half its map
            self.assertEqual(rows['ratio_no_lost'][1], 'INFO')
            self.assertEqual(code, 1)
            eff_check.RATIO_LIMIT = 1000
            rows, _, code, _ = run_fx(base())
            self.assertEqual((rows['ratio_window'][1], code), ('PASS', 0))
        finally:
            eff_check.RATIO_LIMIT = keep


# ---------------------------------------------------------------- facts
ZDBC = """
MOS Configuration:
        version: 5000
        name: 'skzeff'
        vdev_children: 2
        vdev_tree:
            type: 'root'
            id: 0
            guid: 1
            children[0]:
                type: 'disk'
                id: 0
                guid: 2
                path: '/dev/ublkb0'
                is_log: 0
                create_txg: 4
            children[1]:
                type: 'file'
                id: 1
                guid: 3
                path: '/x/log.img'
                is_log: 1
                create_txg: 4
        features_for_read:
"""


def bp_line(vdev, off, data, kind='L0 ZFS plain file', zil=False):
    a, b, c, d = replay_check.fletcher4(data)
    psize = len(data)
    t = 'ZIL intent log' if zil else kind.split(' ', 1)[1]
    lvl = kind.split(' ', 1)[0]
    return (f'objset 0 object 1 level 0 blkid 0 [{lvl} {t}] fletcher4 lz4 unencrypted LE contiguous unique '
            f'single size={psize:x}L/{psize:x}P birth=5L/5P fill=1 '
            f'DVA[0]=<{vdev}:{off:x}:{psize:x}> cksum={a:x}:{b:x}:{c:x}:{d:x}')


class TestFacts(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp(prefix='eff-facts-')
        for s in ('get', 'map', 'zdb', 'zdbc'):
            os.makedirs(os.path.join(self.d, s))
        self.h = hx(7)
        self.img = os.path.join(self.d, 'img')
        self.size = 16 << 20
        blocks = []
        with open(self.img, 'wb') as f:
            f.truncate(self.size)
            for i, off in enumerate((0, 0x20000, 0x80000)):
                data = struct.pack('<I', i + 1) * 1024
                f.seek(off + replay_check.DVA_OFFSET)
                f.write(data)
                blocks.append((0, off, data))
        self.lines = [bp_line(v, o, d) for v, o, d in blocks]
        self.lines.append(bp_line(1, 0x1000, b'z' * 4096, zil=True))          # on the log vdev
        self.write()

    def tearDown(self):
        shutil.rmtree(self.d)

    def write(self, rc=0, extra='', zdbc=ZDBC, get_hex=None, count=None):
        h = self.h
        with open(os.path.join(self.d, 'get', f'{h}.txt'), 'w') as f:
            f.write(f'read\tcommit\t{get_hex or h}\t{self.size}\n')
        with open(os.path.join(self.d, 'get', f'{h}.rc'), 'w') as f:
            f.write('0\n')
        D = replay_check.DVA_OFFSET
        runs = [(D, 0x1000, 'data'), (D + 0x20000, 0x40000, 'data'), (self.size - 4096, 4096, 'zero')]
        ls = [f'extent\t{o}\t{n}\t{k}' for o, n, k in runs]
        ls += ['parent\tnone', 'segment\tS1\t300000', 'segments\t1\t300000', f'map_data_bytes\t{0x41000}']
        with open(os.path.join(self.d, 'map', f'{h}.tsv'), 'w') as f:
            f.write('\n'.join(ls) + '\n')
        with open(os.path.join(self.d, 'zdbc', f'{h}.txt'), 'w') as f:
            f.write(zdbc)
        n = len(self.lines) if count is None else count
        with open(os.path.join(self.d, 'zdb', f'{h}.txt'), 'w') as f:
            f.write('\n'.join(self.lines) + f'\n{extra}\n\tbp count:   {n}\n\tganged count:   0\n')
        with open(os.path.join(self.d, 'zdb', f'{h}.rc'), 'w') as f:
            f.write(f'{rc}\n')

    def facts(self, verify=True):
        return eff_check.commit_facts(self.d, self.h, self.img, verify)

    def test_l_is_the_map_within_the_data_vdevs_blocks(self):
        f = self.facts()
        self.assertEqual((f['data_vdev'], f['log_vdev']), (0, 1))
        # Blocks of 4 KiB at 0, 0x20000, 0x80000 (+4 MiB); the map's runs
        # cover the first and the second, and not the third.
        self.assertEqual(f['alloc'], 3 * 4096)
        self.assertEqual(f['l'], 2 * 4096)
        self.assertEqual(f['map'], 0x1000 + 0x40000 + 4096)
        self.assertEqual(f['label'], 4096)                  # the zero run in the back labels
        self.assertTrue(f['vdev_clause'])
        self.assertEqual(f['log_vdev_dvas'], 1)
        self.assertEqual(f['dvas_nonzil'], 3)
        self.assertTrue(f['from_bucket'])

    def test_overlapping_dvas_are_counted_once(self):
        # The review of #303: the merge before the sweep (plan §6.3) untested.
        data = struct.pack('<I', 2) * 1024                   # the block at 0x20000, a second time
        self.lines.append(bp_line(0, 0x20000, data))
        self.write()
        f = self.facts(verify=False)
        self.assertEqual(f['alloc'], 3 * 4096)
        self.assertEqual(f['l'], 2 * 4096)

    def test_the_checksums_pass_only_at_the_right_offset(self):
        f = self.facts()
        self.assertEqual((f['verify']['copies'], f['verify']['bad']), (3, 0))
        self.assertEqual(f['ctl_offset']['bad'], 3)
        self.assertTrue(f['ctl_logvdev_caught'])

    def test_plant_the_filter_off_counts_the_log_vdev(self):
        f = self.facts()
        with open(os.path.join(self.d, 'zdb', f'{self.h}.txt')) as fh:
            b = replay_check.zdb_blocks(fh.read())
        off = eff_check.counted_dvas(b['bps'], 0, filt=False)
        self.assertTrue(any(v == 1 for v, _, _, _ in off))
        self.assertTrue(f['vdev_clause'])

    def test_a_listing_with_no_log_vdev_dvas_is_relabelled_for_ctl_logvdev(self):
        self.lines = self.lines[:-1]
        self.write()
        f = self.facts()
        self.assertEqual(f['log_vdev_dvas'], 0)
        self.assertTrue(f['ctl_logvdev_caught'])

    def test_a_leak_on_the_log_vdev_alone_is_info(self):
        self.write(rc=3, extra='leaked space: vdev 1, offset 0x2000, size 4096')
        f = self.facts()
        self.assertEqual((f['zdb_verdict'], f['leaks_log']), ('', 1))

    def test_a_leak_on_the_data_vdev_is_a_verdict(self):
        self.write(rc=3, extra='leaked space: vdev 0, offset 0x2000, size 4096')
        self.assertIn('leaks on the data vdev', self.facts()['zdb_verdict'])

    def test_a_ganged_block_is_the_rigs_error(self):
        self.lines[0] = self.lines[0].replace(' contiguous ', ' gang contiguous ')
        self.write()
        with self.assertRaises(eff_check.RigError):
            self.facts()

    def test_an_incomplete_list_is_the_rigs_error(self):
        self.write(count=99)
        with self.assertRaises(eff_check.RigError):
            self.facts()

    def test_a_zdb_timeout_is_the_rigs_error(self):
        self.write(rc=124)
        with self.assertRaises(eff_check.RigError):
            self.facts()

    def test_two_data_vdevs_is_the_rigs_error(self):
        self.write(zdbc=ZDBC.replace('is_log: 1', 'is_log: 0'))
        with self.assertRaises(eff_check.RigError):
            self.facts()

    def test_an_image_of_another_commit_is_not_from_the_bucket(self):
        self.write(get_hex=hx(8))
        self.assertFalse(self.facts()['from_bucket'])

    def test_a_block_with_another_checksum_is_the_rigs_error_when_verifying(self):
        self.lines[1] = self.lines[1].replace('fletcher4', 'sha256')
        self.write()
        with self.assertRaises(eff_check.RigError):
            self.facts()
        self.assertEqual(self.facts(verify=False)['l'], 2 * 4096)

    def test_main_writes_the_facts(self):
        self.assertEqual(eff_check.main(['commit', self.d, self.h, self.img, '--verify']), 0)
        self.assertTrue(os.path.exists(os.path.join(self.d, 'facts', f'{self.h}.json')))


class TestPieces(unittest.TestCase):
    def test_overlap_and_merge(self):
        self.assertEqual(eff_check.merge([(5, 10), (0, 3), (2, 6)]), [(0, 10)])
        self.assertEqual(eff_check.overlap([(0, 10), (20, 30)], [(5, 25)]), 10)
        self.assertEqual(eff_check.overlap([], [(0, 1)]), 0)

    def test_kinds(self):
        k = eff_check.kind_of
        self.assertEqual(k(P + 'seg/X', P, REFS), 'segment')
        self.assertEqual(k(P + 'node/X', P, REFS), 'node')
        self.assertEqual(k(P + 'commit/X', P, REFS), 'commit')
        self.assertEqual(k(REFS, P, REFS), 'refs')
        for o in ('sb/0', 'emap/x', 'skyzfs/manifest/1'):
            self.assertEqual(k(P + o, P, REFS), 'other')

    def test_listing_xml(self):
        page = (b'<?xml version="1.0"?><ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">'
                b'<Contents><Key>a/b</Key><Size>12</Size></Contents><Contents><Key>c</Key><Size>0</Size>'
                b'</Contents></ListBucketResult>')
        self.assertEqual(eff_check.listing_from_xml([page]), [('a/b', 12), ('c', 0)])


PER = 2 * SEG_LEN + 4096 + 500 + 300          # one fixture commit's U: two segments, a node, the commit, its swap
L_FX = (2 * SEG_LEN - 4096) // 2              # one fixture commit's L (facts: half its map)


def judge_dir(fx, k=3, extra=None):
    """eff_check.py judge on the fixture's files -> (exit code, rows by name, summary). extra(d) adds files."""
    d = fx.write(k)
    try:
        if extra:
            extra(d)
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            code = eff_check.main(['judge', d])
        rows = {ln[0]: ln for ln in read_rows(os.path.join(d, 'results.tsv'))}
        with open(os.path.join(d, 'summary.md')) as f:
            return code, rows, f.read()
    finally:
        shutil.rmtree(d)


class TestWindowRule(unittest.TestCase):
    """docs/skyzfs-m4-t0c-plan.md §1: the window starts one commit after the catch-up."""

    def test_c0_is_the_tail_and_the_pins_pass(self):
        rows, _, code, _ = run_fx(base())
        self.assertEqual(rows['window_clear_of_catchup'][1], 'PASS', rows['window_clear_of_catchup'])
        self.assertEqual(rows['window_after_catchup'][1], 'PASS')
        self.assertEqual(code, 0)

    def test_a_window_that_includes_the_tail_fails_window_clear_of_catchup(self):
        # G is 100: the fixture's c0 (group 101) is then the first commit past G, today's rule; its child,
        # the window's c1, is the tail.
        fx = base()
        fx.aged_group = 100
        rows, _, code, _ = run_fx(fx)
        self.assertEqual(rows['window_clear_of_catchup'][1], 'FAIL', rows['window_clear_of_catchup'])
        self.assertEqual(rows['window_after_catchup'][1], 'PASS')     # caught by its own pin only
        self.assertEqual(code, 1)

    def test_a_c0_with_no_parent_fails_window_clear_of_catchup(self):
        fx = base()
        fx.c0_index = 0                       # c0 = B, the first commit of the chain
        rows, _, code, _ = run_fx(fx)
        self.assertEqual(rows['window_clear_of_catchup'][1], 'FAIL', rows['window_clear_of_catchup'])
        self.assertEqual(code, 1)

    def test_a_window_that_skips_two_commits_fails_window_clear_of_catchup(self):
        fx = base(k=4)
        fx.c0_index = 2                       # c0 = T's child
        rows, _, code, _ = run_fx(fx, k=3)
        self.assertEqual(rows['window_clear_of_catchup'][1], 'FAIL', rows['window_clear_of_catchup'])
        self.assertEqual(rows['window_after_catchup'][1], 'PASS')
        self.assertEqual(code, 1)

    def test_the_tails_lines_are_exact_and_outside_the_window(self):
        fx = base()
        fx.facts_override[hx(1)] = {'l': 10000}          # the tail's L differs from the window's cuts'
        rows, _, code, _ = run_fx(fx)
        self.assertEqual(int(rows['tail_u'][2]), PER)
        self.assertEqual(int(rows['tail_l'][2]), 10000)
        self.assertEqual(int(rows['tail_map'][2]), 2 * SEG_LEN - 4096)
        self.assertEqual(rows['tail_groups'][2], '101 .. 101')
        self.assertEqual(rows['tail_ratio'][2], f'{PER / 10000:.3f}')
        self.assertEqual(int(rows['u_total'][2]), 3 * PER)                # the tail is never in U
        self.assertEqual(int(rows['l_total'][2]), 3 * L_FX)
        self.assertEqual(rows['ratio_window'][2], f'{3 * PER / (3 * L_FX):.3f}')
        self.assertEqual(code, 0)

    def test_the_window_first_cuts_are_printed(self):
        fx = base()
        fx.facts_override[hx(3)] = {'l': 50000}
        rows, _, _, _ = run_fx(fx)
        self.assertEqual(rows['window_first_cuts'][2],
                         f'c1 {PER / L_FX:.3f}, c2 {PER / 50000:.3f}, c3 {PER / L_FX:.3f}')

    def test_a_first_cut_above_1_10_is_flagged_and_at_1_10_is_not(self):
        # c1's U made a multiple of 11 (a 3-byte PUT more), so that U / L is exactly 1.10 at L = 10 U / 11.
        extra = (11 - PER % 11) % 11

        def more(fx, i):
            if i == 2:
                fx.req('PUT', f'{P}node/extra', extra)
        u = PER + extra
        at = 10 * u // 11
        fx = base(between=more)
        fx.facts_override[hx(2)] = {'l': at}
        rows, _, code, _ = run_fx(fx)
        self.assertNotIn('window_first_cut_high', rows)
        self.assertEqual(code, 0)
        fx = base(between=more)
        fx.facts_override[hx(2)] = {'l': at - 1}
        rows, _, code, _ = run_fx(fx)
        self.assertEqual(rows['window_first_cut_high'][1], 'INFO')
        self.assertEqual(rows['window_first_cut_high'][2], f'{u / (at - 1):.3f}')
        self.assertIn(hx(2)[:16], rows['window_first_cut_high'][3])
        self.assertEqual(code, 0)                                          # not a failure


def seed_none(reason):
    def add(d):
        with open(os.path.join(d, 'seed.txt'), 'w') as f:
            f.write(f'none {reason}\n')
    return add


class TestStoreRoom(unittest.TestCase):
    """docs/skyzfs-m4-t0c-plan.md §2: store_room in a run whose window was read."""

    def test_room_passes(self):
        rows, _, code, _ = run_fx(base())
        self.assertEqual(rows['store_room'][1], 'PASS', rows['store_room'])
        self.assertEqual(code, 0)

    def test_a_507_before_cks_swap_with_store_txt_at_room_fails(self):
        def refused(fx, i):
            if i == 3:
                fx.req('PUT', f'{P}seg/SX507', 5000, outcome='refused', status='507')
        rows, _, code, _ = run_fx(base(between=refused))
        self.assertEqual(rows['store_room'][1], 'FAIL', rows['store_room'])
        self.assertEqual(code, 1)

    def test_a_full_store_before_ck_with_the_window_read_fails(self):
        fx = base()
        fx.store.update(state='full', phase='window', cause='cap')
        rows, _, code, _ = run_fx(fx)
        self.assertEqual(rows['store_room'][1], 'FAIL', rows['store_room'])
        self.assertEqual(code, 1)

    def test_a_cap_after_ck_gives_up_the_seed_and_measures_the_window(self):
        fx = base()
        fx.store.update(state='full', phase='after_ck', cause='cap')
        code, rows, _ = judge_dir(fx, extra=seed_none('store full: the bucket would pass the cap'))
        self.assertEqual(rows['store_room'][1], 'PASS', rows['store_room'])
        self.assertEqual(rows['ratio_seed'][1], 'NOT MEASURED')
        self.assertIn('store full', rows['ratio_seed'][3])
        self.assertEqual(rows['ratio_window'][1], 'INFO')
        self.assertEqual(code, 0)

    def test_a_507_after_ck_leaves_the_window_measured(self):
        fx = base()
        fx.req('PUT', f'{P}seg/SSEED', 8000, outcome='refused', status='507')     # in the seed
        rows, _, code, _ = run_fx(fx)
        self.assertEqual(rows['store_room'][1], 'PASS', rows['store_room'])
        self.assertEqual(rows['u_lost_attributed'][1], 'PASS', rows['u_lost_attributed'])
        self.assertEqual(rows['ratio_seed'][1], 'NOT MEASURED')
        self.assertIn('store full', rows['ratio_seed'][3])
        self.assertEqual(rows['ratio_window'][1], 'INFO')
        self.assertEqual(code, 0)

    def test_no_store_txt_is_the_rigs_error(self):
        fx = base()
        fx.store = None
        code, _, _ = judge_dir(fx)
        self.assertEqual(code, 2)

    def test_a_full_store_with_no_cause_is_the_rigs_error(self):
        fx = base()
        fx.store.update(state='full')
        code, _, summary = judge_dir(fx)
        self.assertEqual(code, 2)
        self.assertIn('store.txt', summary)


def store_fx(**over):
    """A run stopped by a full store in the window wait (catchup.txt at `opened`): the cap tripped. fx: the run
    up to the stop."""
    fx = over.pop('fx', None) or base(lost=False)
    notes = over.pop('notes', [])
    fx.store.update(state='full', phase='window', cause='cap', bucket=30 << 30,
                    limit=(32 << 30) - (2 << 30) - (64 << 20), put_lines=len(fx.lines), proxy_notes=len(notes))
    fx.store.update(over.pop('store', {}))
    fx.catchup.update(over.pop('catchup', {}))
    fx.hit_status = {'cuts': 300, 'uploaded': 30, 'cuts_replaced': 260, 'cuts_abandoned': 10,
                     'upload_cuts_lost': 10, 'upload_errors': 0, 'upload_state': 'reading'}
    fx.hit_status.update(over.pop('status', {}))
    fx.hit_notes = notes
    return fx


def stop_files(fx):
    def add(d):
        with open(os.path.join(d, 'status-close.txt'), 'w') as f:
            f.write(''.join(f'{a} {b}\n' for a, b in fx.hit_status.items() if b is not None))
        with open(os.path.join(d, 'put-count.log'), 'w') as f:
            f.write(''.join(f'{n}\t{t}\n' for n, t in fx.hit_notes))
    return add


def judge_store(fx):
    d = fx.write(3)
    try:
        stop_files(fx)(d)
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            code = eff_check.main(['judge', d])
        rows = {}
        if os.path.exists(os.path.join(d, 'results.tsv')):
            rows = {ln[0]: ln for ln in read_rows(os.path.join(d, 'results.tsv'))}
        with open(os.path.join(d, 'summary.md')) as f:
            return code, rows, f.read()
    finally:
        shutil.rmtree(d)


def store_now(fx):
    """`eff_check.py store DIR` at the stop: no total line yet."""
    d = fx.write(3)
    try:
        with open(os.path.join(d, 'put-log.tsv')) as f:
            lines = [ln for ln in f if not ln.startswith('total')]
        with open(os.path.join(d, 'put-log.tsv'), 'w') as f:
            f.write(''.join(lines))
        stop_files(fx)(d)
        out = io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
            code = eff_check.main(['store', d])
        summary = ''
        if os.path.exists(os.path.join(d, 'summary.md')):
            with open(os.path.join(d, 'summary.md')) as f:
                summary = f.read()
        return code, out.getvalue(), summary
    finally:
        shutil.rmtree(d)


class TestStoreFull(unittest.TestCase):
    """docs/skyzfs-m4-t0c-plan.md §2: NOT MEASURED (store full), a cause of its own."""

    def test_the_cap_before_ck_alone_is_not_measured_and_exit_0(self):
        code, rows, summary = judge_store(store_fx())
        self.assertEqual(code, 0)
        self.assertEqual(rows['store_room'][1], 'NOT MEASURED')
        self.assertEqual(rows['ratio_window'][1], 'NOT MEASURED')
        self.assertIn('store full: cap in the window', rows['ratio_window'][3])
        self.assertEqual((rows['u_total_match'][1], rows['refs_chain'][1]), ('PASS', 'PASS'))
        self.assertEqual(rows['catchup_bound_hit'][1], 'PASS')
        self.assertEqual(rows['window_clear_of_catchup'][1], 'NOT MEASURED')
        self.assertIn('NOT MEASURED (store full)', summary)
        self.assertNotIn('| FAIL |', summary)

    def test_the_floor_alone_is_not_measured_and_exit_0(self):
        code, rows, _ = judge_store(store_fx(store={'cause': 'floor', 'fs_free': 1 << 30, 'bucket': 20 << 30}))
        self.assertEqual(code, 0)
        self.assertIn('store full: floor in the window', rows['store_room'][3])

    def test_a_store_full_in_the_catch_up_is_read(self):
        fx = store_fx(store={'phase': 'catchup'})
        fx.catchup.update(state='store_full', head_group=95, aged_group=99, seconds=600)
        code, rows, _ = judge_store(fx)
        self.assertEqual(code, 0)
        self.assertEqual(rows['catchup_bound_hit'][1], 'NOT MEASURED')
        self.assertEqual(rows['store_room'][1], 'NOT MEASURED')

    def test_a_full_store_with_u_total_disagreeing_is_exit_1(self):
        fx = store_fx()
        fx.total_delta = 1
        code, rows, _ = judge_store(fx)
        self.assertEqual(rows['u_total_match'][1], 'FAIL')
        self.assertEqual(code, 1)

    def test_a_full_store_with_the_refs_chain_broken_is_exit_1(self):
        fx = store_fx()
        oks = [r for r in fx.lines if r['key'] == REFS and r['method'] == 'PUT' and r['outcome'] == 'ok']
        oks[3]['if_match'] = '"0123456789abcdef0123456789abcdef"'
        code, rows, _ = judge_store(fx)
        self.assertEqual(rows['refs_chain'][1], 'FAIL')
        self.assertEqual(code, 1)

    def test_507s_before_ck_with_upload_errors_all_507_are_the_store_and_exit_0(self):
        # Two errors, two PUTs refused 507: each error has its 507 (the review of #310).
        fx = store_fx(store={'cause': '507', 'n507': 2},
                      status={'upload_errors': 2, 'upload_state': 'backoff',
                              'upload_last_error': 'object storage: store: backend error: put: service error'})
        for seg in [r for r in fx.lines if '/seg/' in r['key']][:2]:
            seg['outcome'], seg['status'] = 'refused', '507'
        code, rows, _ = judge_store(fx)
        self.assertEqual(code, 0, rows)
        self.assertIn('refused PUTs by status: 507 x2', rows['store_room'][3])

    def test_a_refusal_other_than_507_is_the_rigs_error(self):
        fx = store_fx(status={'upload_errors': 2})
        seg = next(r for r in fx.lines if '/seg/' in r['key'])
        seg['outcome'], seg['status'] = 'refused', '500'
        code, _, summary = judge_store(fx)
        self.assertEqual(code, 2)
        self.assertIn('store full, with refused PUTs other than 507: 500', summary)

    def test_upload_errors_with_no_507_are_the_rigs_error(self):
        code, _, summary = judge_store(store_fx(status={'upload_errors': 3}))
        self.assertEqual(code, 2)
        self.assertIn('store full, with upload errors beyond the PUTs refused 507 (3 > 0)', summary)

    def test_a_proxy_fault_or_a_missing_counter_is_the_rigs_error(self):
        code, _, summary = judge_store(store_fx(notes=[(5, 'seq 40: aborted in the answer')]))
        self.assertEqual(code, 2)
        self.assertIn('store full, with proxy faults', summary)
        code, _, summary = judge_store(store_fx(status={'uploaded': None}))
        self.assertEqual(code, 2)
        self.assertIn('store full, with counters missing: uploaded', summary)

    def test_store_at_the_stop_goes_on_when_the_store_is_the_only_cause(self):
        code, said, summary = store_now(store_fx())
        self.assertEqual(code, 0)
        self.assertIn('store full: cap in the window', said)
        self.assertEqual(summary, '')

    def test_store_at_the_stop_ends_at_once_on_another_cause(self):
        code, said, summary = store_now(store_fx(status={'upload_errors': 3}))
        self.assertEqual(code, 2)
        for text in (said, summary):
            self.assertIn('store full, with upload errors', text)
            self.assertIn('upload_errors 3', text)


def raced_store(swap, **over):
    """A run stopped by a full store, with one more cut before the stop whose swap is made by swap(fx, h)."""
    fx, h = base(lost=False), hx(5)
    for k in range(2):
        fx.segment(50 + k)
    fx.commit_object(h, fx.state['head'])
    fx.segs[h], fx.pending = list(fx.pending), []
    swap(fx, h)
    return store_fx(fx=fx, **over)


def raced_renewal(fx, h, winner=True, again=True, times=1):
    """The reverse race: the swap to h takes the version a renewal was built on, and the renewal is refused 412
    and made again. winner=False: no swap took it. again=False: no renewal after it."""
    before, state = fx.etag, fx.state
    if winner:
        fx.swap(h)
    for _ in range(times):
        fx.refs_put(fx.new_state(base=state), outcome='refused', if_match=before)
    if again:
        fx.renew()
    if not winner:
        fx.swap(h)


class TestStoreFullRaces(unittest.TestCase):
    """Runs 51933785638 and 52115486283: a full store whose log holds one swap refused 412 behind a lease renewal
    was the rig's error. The uploader's own two writers of the refs object race; the loser writes again."""

    def clean(self, fx, races):
        code, said, summary = store_now(fx)
        self.assertEqual((code, summary), (0, ''), said)
        code, rows, summary = judge_store(fx)
        self.assertEqual(code, 0, summary)
        self.assertEqual(rows['store_room'][1], 'NOT MEASURED')
        self.assertIn('refused PUTs by status: 412 x', rows['store_room'][3])
        self.assertEqual(rows['stop_refs_races'][1:3], ['INFO', races])

    def error(self, fx, status='412', words=''):
        code, said, _ = store_now(fx)
        judged, _, summary = judge_store(fx)
        for code, said in ((code, said), (judged, summary)):
            self.assertEqual(code, 2, said)
            self.assertIn(f'store full, with refused PUTs other than 507: {status}:', said)
            self.assertIn(words, said)

    def test_a_swap_refused_behind_a_renewal_is_no_cause(self):
        self.clean(raced_store(raced_swap), '1 300')
        self.clean(raced_store(lambda fx, h: raced_swap(fx, h, 2)), '2 600')

    def test_a_renewal_refused_behind_a_swap_is_no_cause(self):
        self.clean(raced_store(raced_renewal), '1 300')

    def test_the_retry_may_land_after_the_last_check(self):
        # store_check reads the log, then the status is read: the retry's line can come in between.
        fx = raced_store(raced_swap)
        fx.store['put_lines'] = len(fx.lines) - 1
        self.clean(fx, '1 300')

    def test_no_refusal_is_printed_as_none(self):
        _, rows, _ = judge_store(store_fx())
        self.assertEqual(rows['stop_refs_races'][2], '0 0')

    def test_a_swap_refused_with_no_renewal_is_the_rigs_error(self):
        def swap(fx, h):
            refused_swap(fx, h, fx.etag)
            fx.swap(h)
        self.error(raced_store(swap), words='no ok renewal')

    def test_one_renewal_accounts_for_one_refusal(self):
        def swap(fx, h):
            before = fx.etag
            fx.renew()
            refused_swap(fx, h, before)
            refused_swap(fx, h, before)
            fx.swap(h)
        self.error(raced_store(swap), words='no ok renewal')

    def test_one_renewal_accounts_for_one_refusal_across_two_cuts(self):
        def swap(fx, h):
            a = hx(0xaa)
            fx.commit_object(a, fx.state['head'])
            before = fx.etag
            fx.renew()
            refused_swap(fx, h, before)
            refused_swap(fx, a, before)
            fx.swap(h)
            fx.swap(a)
        self.error(raced_store(swap), words='no ok renewal')

    def test_a_refused_swap_that_never_lands_is_the_rigs_error(self):
        def swap(fx, h):
            before = fx.etag
            fx.renew()
            refused_swap(fx, h, before)
        self.error(raced_store(swap), words='no ok swap to it after')

    def test_a_swap_refused_after_its_own_landed_is_the_rigs_error(self):
        def swap(fx, h):
            before = fx.etag
            fx.renew()
            fx.swap(h)
            refused_swap(fx, h, before)
        self.error(raced_store(swap), words='no ok swap to it after')

    def test_a_retry_of_another_row_is_the_rigs_error(self):
        def swap(fx, h):
            before = fx.etag
            fx.renew()
            refused_swap(fx, h, before)
            fx.refs_put(fx.new_state(head=h, row=hx(0xbb)))
        self.error(raced_store(swap), words='no ok retry')

    def test_a_renewal_refused_with_no_swap_is_the_rigs_error(self):
        self.error(raced_store(lambda fx, h: raced_renewal(fx, h, winner=False)), words='no ok swap of its own')

    def test_one_swap_accounts_for_one_refused_renewal(self):
        self.error(raced_store(lambda fx, h: raced_renewal(fx, h, times=2)), words='no ok swap of its own')

    def test_a_refused_renewal_with_none_after_it_is_the_rigs_error(self):
        self.error(raced_store(lambda fx, h: raced_renewal(fx, h, again=False)), words='no ok renewal after it')

    def test_a_swap_that_began_after_the_refusal_did_not_cause_it(self):
        def swap(fx, h):
            before, state = fx.etag, fx.state
            fx.refs_put(fx.new_state(base=state), outcome='refused', if_match=before)
            fx.swap(h)
            fx.renew()
        self.error(raced_store(swap), words='no ok swap of its own')

    def test_a_412_of_another_object_is_the_rigs_error(self):
        for key in ('seg/S9999', f'commit/{hx(5)}', 'node/0505', 'base'):
            def swap(fx, h):
                raced_swap(fx, h)
                fx.req('PUT', f'{P}{key}', 500, outcome='refused')
            self.error(raced_store(swap), words='not a swap or a renewal')

    def test_a_raced_swap_refused_with_another_status_is_the_rigs_error(self):
        for status in ('409', '500', '503'):
            def swap(fx, h):
                before = fx.etag
                fx.renew()
                refused_swap(fx, h, before, status=status)
                fx.swap(h)
            self.error(raced_store(swap), status=status)

            def renewal(fx, h):
                raced_renewal(fx, h)
                next(r for r in fx.lines if r['outcome'] == 'refused')['status'] = status
            self.error(raced_store(renewal), status=status)

    def test_a_race_does_not_hide_another_cause(self):
        code, said, _ = store_now(raced_store(raced_swap, status={'upload_errors': 1}))
        self.assertEqual(code, 2)
        self.assertIn('upload errors beyond the PUTs refused 507 (1 > 0)', said)

    def test_a_412_whose_body_has_no_decoding_is_the_rigs_error(self):
        fx = raced_store(raced_swap)
        refused = next(r['seq'] for r in fx.lines if r['outcome'] == 'refused')
        fx.bodies[refused] = None
        self.error(fx, words='unclassifiable')

    def test_a_refusal_on_a_version_of_another_writer_is_the_rigs_error(self):
        fx = raced_store(raced_swap)
        next(r for r in fx.lines if r['outcome'] == 'refused')['if_match'] = '"another"'
        self.assertEqual(store_now(fx)[0], 2)
        code, _, summary = judge_store(fx)
        self.assertEqual(code, 2)
        self.assertIn('which no ok PUT of the refs key in the log answered', summary)

    def test_a_412_written_before_an_earlier_requests_line_is_read(self):
        # The proxy writes a line when a request ends: a GET that began before the refused swap and ends after it
        # has the later line. The stop's put_lines counts lines, so the 412 is in them and the GET is not.
        def swap(fx, h):
            fx.get(REFS)
            fx.lines[-1]['done'] = fx.lines[-1]['seq'] + 1.5
            refused_swap(fx, h, fx.etag)
        fx = raced_store(swap)
        fx.store['put_lines'] = len(fx.lines) - 1
        self.error(fx, words='no ok swap to it after')

    def with_owner(self, race, seq_of, line):
        """raced_store(race), one of the race's four refs bodies with LINE as its owner."""
        fx = raced_store(race)
        refused = next(r['seq'] for r in fx.lines if r['outcome'] == 'refused')
        seq = {'base': max(s for s in fx.bodies if s < refused - 1), 'winner': refused - 1,
               'refused': refused, 'retry': refused + 1}[seq_of]
        fx.bodies[seq] = fx.bodies[seq][:-1] + [line]
        return fx

    def test_a_race_whose_lease_is_not_one_holders_is_the_rigs_error(self):
        for race in (raced_swap, raced_renewal):
            for seq_of in ('base', 'winner', 'refused', 'retry'):
                # Another holder, another epoch, no owner row.
                for line in ('owner\tnode-b:m\t1\t5000', 'owner\tnode-a:m\t2\t5000', 'owner\tnone'):
                    with self.subTest(race=race.__name__, seq_of=seq_of, line=line):
                        self.error(self.with_owner(race, seq_of, line), words="not one holder's at one epoch")

    def test_a_release_in_place_of_a_renewal_is_the_rigs_error(self):
        # A release keeps the holder and the epoch and sets the expiry to 0 (skynbd-refs, lease::release).
        released = 'owner\tnode-a:m\t1\t0'
        for race, seq_of in ((raced_swap, 'winner'), (raced_renewal, 'refused'), (raced_renewal, 'retry')):
            with self.subTest(race=race.__name__, seq_of=seq_of):
                self.error(self.with_owner(race, seq_of, released), words='a renewal among them is a release')
        # The base may be a lease that was let go: the renewal takes it up again (lease::renew).
        for race in (raced_swap, raced_renewal):
            with self.subTest(race=race.__name__, seq_of='base'):
                self.clean(self.with_owner(race, 'base', released), '1 300')

    def test_a_body_kept_after_the_decoding_is_no_error(self):
        # The proxy still runs while the bodies are decoded: a refs PUT after it has no decoding, at the stop
        # and in the judge. In a run whose window is read (load) it is the rig's error.
        fx = raced_store(lambda fx, h: (raced_swap(fx, h), fx.renew()))
        d = fx.write(3)
        try:
            stop_files(fx)(d)
            for ext in ('rc', 'tsv'):
                os.remove(os.path.join(d, 'refs-decoded', f'{max(fx.bodies)}.{ext}'))
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(eff_check.main(['judge', d]), 0)
            with self.assertRaisesRegex(eff_check.RigError, 'decode-refs of seq .* ended with nothing'):
                eff_check.load(d)
        finally:
            shutil.rmtree(d)


class TestReview310(unittest.TestCase):
    """The review of #310 (issuecomment-7760152984): the store's cause, lost_cut_bytes, the wording."""

    def test_upload_errors_beyond_the_507s_are_the_rigs_error(self):
        # One PUT refused 507 and three upload errors: two are not the store's.
        fx = store_fx(store={'cause': '507', 'n507': 1}, status={'upload_errors': 3})
        seg = next(r for r in fx.lines if '/seg/' in r['key'])
        seg['outcome'], seg['status'] = 'refused', '507'
        code, _, summary = judge_store(fx)
        self.assertEqual(code, 2)
        self.assertIn('store full, with upload errors beyond the PUTs refused 507 (3 > 1)', summary)
        code, said, _ = store_now(fx)
        self.assertEqual(code, 2)
        self.assertIn('upload errors beyond the PUTs refused 507', said)

    def test_one_error_more_than_the_507s_is_the_rigs_error(self):
        fx = store_fx(store={'cause': '507', 'n507': 2}, status={'upload_errors': 3})
        for seg in [r for r in fx.lines if '/seg/' in r['key']][:2]:
            seg['outcome'], seg['status'] = 'refused', '507'
        code, _, summary = judge_store(fx)
        self.assertEqual(code, 2)
        self.assertIn('upload errors beyond the PUTs refused 507 (3 > 2)', summary)

    def test_at_the_stop_a_half_written_last_line_is_left_out(self):
        # The proxy still runs at the stop: its last line may be cut short (the review of #312).
        fx = store_fx()
        d = fx.write(3)
        try:
            with open(os.path.join(d, 'put-log.tsv')) as f:
                every = f.readlines()
            lines = [ln for ln in every if not ln.startswith('total')]
            whole_total = ''.join(ln for ln in every if ln.startswith('total'))
            with open(os.path.join(d, 'put-log.tsv'), 'w') as f:
                f.write(''.join(lines) + '999\t12')
            stop_files(fx)(d)
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(eff_check.main(['store', d]), 0)
            # Once the proxy has ended the log is whole: the judge refuses such a line, even after the total
            # (the same log, whole, is judged exit 0).
            with open(os.path.join(d, 'put-log.tsv'), 'w') as f:
                f.write(''.join(lines) + whole_total)
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(eff_check.main(['judge', d]), 0)
            with open(os.path.join(d, 'put-log.tsv'), 'a') as f:
                f.write('999\t12')
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(eff_check.main(['judge', d]), 2)
        finally:
            shutil.rmtree(d)

    def test_upload_errors_up_to_the_507s_are_the_store(self):
        fx = store_fx(store={'cause': '507', 'n507': 3}, status={'upload_errors': 2})
        for seg in [r for r in fx.lines if '/seg/' in r['key']][:3]:
            seg['outcome'], seg['status'] = 'refused', '507'
        code, rows, _ = judge_store(fx)
        self.assertEqual(code, 0, rows)

    def test_the_not_measured_line_names_lost_cut_bytes(self):
        code, rows, summary = judge_store(store_fx(status={'lost_cut_bytes': 29058228224}))
        self.assertEqual(code, 0)
        first = summary.splitlines()[0]
        self.assertTrue(first.startswith('Exit 0: NOT MEASURED (store full)'), first)
        self.assertIn('lost_cut_bytes 29058228224', first)
        self.assertEqual(rows['stop_lost_cut_bytes'][2], '29058228224')
        self.assertIn('lost_cut_bytes 29058228224', rows['store_room'][3])

    def test_no_lost_cut_bytes_is_said(self):
        code, _, summary = judge_store(store_fx())
        self.assertEqual(code, 0)
        self.assertIn('lost_cut_bytes not in the status', summary.splitlines()[0])

    def test_the_phase_is_worded_after_ck(self):
        fx = base()
        fx.store.update(phase='after_ck')
        rows, _, _, _ = run_fx(fx)
        self.assertIn('room at the last check, after cK:', rows['store_room'][3])
        fx = base()
        fx.store.update(state='full', phase='after_ck', cause='cap')
        code, rows, _ = judge_dir(fx, extra=seed_none('store full'))
        self.assertIn('cap after cK:', rows['store_room'][3])
        self.assertNotIn('after ck', rows['store_room'][3])

    def test_the_catch_up_phase_is_worded(self):
        fx = store_fx(store={'phase': 'catchup'})
        fx.catchup.update(state='store_full', head_group=95, aged_group=99, seconds=600)
        code, rows, _ = judge_store(fx)
        self.assertIn('store full: cap in the catch-up:', rows['store_room'][3])


def attempt_dir(root, run, image, autotrim, exit_code=0, head=None, rows=(), lost=None):
    """One record job's artifact as step 7 downloads it: ROOT/RUN/eff-rig-IMAGE-autotrim-X/."""
    d = os.path.join(root, str(run), f'eff-rig-{image}-autotrim-{autotrim}')
    os.makedirs(d)
    if exit_code is None:
        return d
    head = head or {0: 'every pin PASS, every control CAUGHT; the ratios are INFO (the baseline)',
                    1: 'a verdict: a pin FAIL or a control MISSED',
                    2: "the rig's own error, not a verdict: x"}[exit_code]
    with open(os.path.join(d, 'summary.md'), 'w') as f:
        f.write(f'Exit {exit_code}: {head}.\n\n')
    with open(os.path.join(d, 'results.tsv'), 'w') as f:
        f.write(''.join('\t'.join(r) + '\n' for r in rows))
    if lost is not None:
        with open(os.path.join(d, 'status-close.txt'), 'w') as f:
            f.write(f'lost_cut_bytes {lost}\nuploaded 6\n')
    return d


def opened(ratio, tail='1.100', c1='1.010'):
    return [('ratio_window', 'INFO', ratio, 'x'), ('tail_ratio', 'INFO', tail, ''),
            ('window_first_cuts', 'INFO', f'c1 {c1}, c2 1.002', '')]


FULL = 'NOT MEASURED (store full): the store filled before cK, lost_cut_bytes 29058228224'
BOUND = 'NOT MEASURED (uploader did not catch up within 30 min): the catch-up bound was hit'
NM = [('ratio_window', 'NOT MEASURED', '', 'store full')]


def attempts(root):
    out = io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(io.StringIO()):
        code = eff_check.main(['attempts', root])
    lines = [ln.split('\t') for ln in out.getvalue().splitlines()]
    return code, [ln for ln in lines if ln[0] == 'attempt'], {(ln[1], ln[2]): ln for ln in lines if ln[0] == 'row'}


class TestAttempts(unittest.TestCase):
    """docs/skyzfs-m4-t0c-plan.md §5: step 7's attempt rule, read from the artifacts."""

    def setUp(self):
        self.root = tempfile.mkdtemp()

    def tearDown(self):
        shutil.rmtree(self.root)

    def test_each_attempts_outcome_and_figures(self):
        attempt_dir(self.root, 11, 'ubuntu-26.04', 'off', rows=opened('1.006', '1.026', '1.014'), lost=4400000000)
        attempt_dir(self.root, 12, 'ubuntu-26.04', 'off', head=FULL, rows=NM, lost=29058228224)
        attempt_dir(self.root, 13, 'ubuntu-26.04', 'off', head=BOUND, rows=NM, lost=70000000000)
        attempt_dir(self.root, 14, 'ubuntu-26.04', 'off', exit_code=2)
        attempt_dir(self.root, 15, 'ubuntu-26.04', 'off', exit_code=None)          # no summary at all
        code, att, _ = attempts(self.root)
        self.assertEqual(code, 0)
        self.assertEqual([a[3:] for a in att], [
            ['11', 'opened', '1.006', '1.026', '1.014', '4400000000'],
            ['12', 'catch-up failed (store full)', '-', '-', '-', '29058228224'],
            ['13', 'catch-up failed (bound)', '-', '-', '-', '70000000000'],
            ['14', 'rig error', '-', '-', '-', '-'],
            ['15', 'rig error', '-', '-', '-', '-']])

    def test_a_rows_rate_counts_failed_catch_ups_and_not_rig_errors(self):
        attempt_dir(self.root, 11, 'ubuntu-26.04', 'off', rows=opened('1.006'))
        attempt_dir(self.root, 12, 'ubuntu-26.04', 'off', head=FULL, rows=NM)
        attempt_dir(self.root, 13, 'ubuntu-26.04', 'off', head=BOUND, rows=NM)
        attempt_dir(self.root, 14, 'ubuntu-26.04', 'off', exit_code=2)
        _, _, rows = attempts(self.root)
        self.assertEqual(rows[('ubuntu-26.04', 'off')][3:], ['3', '1', '1/3', '1.006', '1', '-'])

    def test_a_rows_ratio_is_the_median_of_its_opened_windows(self):
        for run, r in ((11, '1.006'), (12, '1.300'), (13, '1.010')):
            attempt_dir(self.root, run, 'ubuntu-26.04', 'on', rows=opened(r))
        _, _, rows = attempts(self.root)
        self.assertEqual(rows[('ubuntu-26.04', 'on')][3:], ['3', '3', '3/3', '1.010', '3', '-'])

    def test_a_row_with_no_window_is_not_measured(self):
        attempt_dir(self.root, 11, 'ubuntu-26.04', 'off', head=FULL, rows=NM)
        attempt_dir(self.root, 12, 'ubuntu-26.04', 'off', head=FULL, rows=NM)
        _, _, rows = attempts(self.root)
        self.assertEqual(rows[('ubuntu-26.04', 'off')][3:], ['2', '0', '0/2', 'NOT MEASURED', '0', '-'])

    def test_arm_with_autotrim_on_is_observed_and_never_a_baseline(self):
        # §5, the lead's ruling on #312: no number in the baseline column for it this round.
        for run, r in ((11, '1.023'), (12, '1.016'), (13, '1.020')):
            attempt_dir(self.root, run, 'ubuntu-26.04-arm', 'on', rows=opened(r))
        _, _, rows = attempts(self.root)
        self.assertEqual(rows[('ubuntu-26.04-arm', 'on')][3:],
                         ['3', '3', '3/3', 'not a baseline row (§4 item 4)', '-',
                          'observed, not a baseline: 3/3 windows, 1.020'])
        shutil.rmtree(os.path.join(self.root, '11'))
        attempt_dir(self.root, 11, 'ubuntu-26.04-arm', 'on', head=FULL, rows=NM)
        _, _, rows = attempts(self.root)
        self.assertEqual(rows[('ubuntu-26.04-arm', 'on')][6:],
                         ['not a baseline row (§4 item 4)', '-', 'observed, not a baseline: 2/3 windows, 1.018'])

    def test_rows_are_kept_apart_by_image_and_autotrim(self):
        attempt_dir(self.root, 11, 'ubuntu-26.04', 'on', rows=opened('1.006'))
        attempt_dir(self.root, 11, 'ubuntu-26.04-arm', 'on', head=FULL, rows=NM)
        attempt_dir(self.root, 11, 'ubuntu-26.04', 'off', rows=opened('1.020'))
        _, _, rows = attempts(self.root)
        self.assertEqual(sorted(rows),
                         [('ubuntu-26.04', 'off'), ('ubuntu-26.04', 'on'), ('ubuntu-26.04-arm', 'on')])
        self.assertEqual(rows[('ubuntu-26.04-arm', 'on')][5], '0/1')
        self.assertEqual(rows[('ubuntu-26.04', 'off')][6], '1.020')
        self.assertEqual(rows[('ubuntu-26.04', 'on')][6], '1.006')

    def test_a_verdict_is_exit_1_and_never_averaged_away(self):
        attempt_dir(self.root, 11, 'ubuntu-26.04', 'on', rows=opened('1.006'))
        attempt_dir(self.root, 12, 'ubuntu-26.04', 'on', exit_code=1)
        code, att, rows = attempts(self.root)
        self.assertEqual(code, 1)
        self.assertEqual(att[1][4], 'verdict')
        self.assertEqual(rows[('ubuntu-26.04', 'on')][3:5], ['2', '1'])

    def test_an_exit_0_it_cannot_read_is_the_rigs_error(self):
        attempt_dir(self.root, 11, 'ubuntu-26.04', 'on', head='something else', rows=NM)
        code, _, _ = attempts(self.root)
        self.assertEqual(code, 2)

    def test_a_crash_is_exit_2_not_a_verdict(self):
        attempt_dir(self.root, 11, 'ubuntu-26.04', 'on', rows=opened('n/a'))
        code, _, _ = attempts(self.root)
        self.assertEqual(code, 2)
        code, _, _ = attempts(os.path.join(self.root, 'no-such-root'))
        self.assertEqual(code, 2)

    def test_an_existing_empty_root_is_the_rigs_error(self):
        # Nothing downloaded is not a table with no rows (the review of #312).
        code, att, rows = attempts(self.root)
        self.assertEqual((code, att, rows), (2, [], {}))
        os.makedirs(os.path.join(self.root, '11'))                     # a run folder with nothing in it
        code, _, _ = attempts(self.root)
        self.assertEqual(code, 2)

    def test_a_missing_artifact_is_the_rigs_error_not_a_dropped_attempt(self):
        for run in (11, 12):
            attempt_dir(self.root, run, 'ubuntu-26.04', 'on', rows=opened('1.006'))
        attempt_dir(self.root, 11, 'ubuntu-26.04', 'off', rows=opened('1.010'))
        err = io.StringIO()
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(err):
            code = eff_check.main(['attempts', self.root])
        self.assertEqual(code, 2)
        self.assertIn('run 12 has no artifact for ubuntu-26.04 autotrim off', err.getvalue())
        os.makedirs(os.path.join(self.root, '13'))                     # a run with no artifact at all
        attempt_dir(self.root, 12, 'ubuntu-26.04', 'off', rows=opened('1.010'))
        code, _, _ = attempts(self.root)
        self.assertEqual(code, 2)


class TestEncrypted(unittest.TestCase):
    """A run on an encrypted volume: node B's map line `segment_bytes stored`, the stored bytes judged against the
    plaintext L, and the plaintext-based figure beside them (S14)."""

    def fx(self):
        fx = base()
        fx.encrypted = True
        return fx

    def fails(self, fx, pin):
        rows, _, code, _ = run_fx(fx)
        self.assertEqual(rows[pin][1], 'FAIL', rows[pin])
        self.assertEqual(code, 1)
        return rows[pin][3]

    def rig_error(self, fx, words):
        d = fx.write(3)
        try:
            with self.assertRaisesRegex(eff_check.RigError, words):
                eff_check.load(d)
        finally:
            shutil.rmtree(d)

    @staticmethod
    def map_text(data, segs, map_data=None, label=True):
        return (f'extent\t0\t{data}\tdata\nparent\t{hx(2)}\n'
                + ''.join(f'segment\tS003{i}\t{n}\n' for i, n in enumerate(segs))
                + f'segments\t{len(segs)}\t{sum(segs)}\nmap_data_bytes\t{data if map_data is None else map_data}\n'
                + ('segment_bytes\tstored\n' if label else ''))

    def test_an_encrypted_run_passes_every_pin_and_catches_every_control(self):
        rows, _, code, run = run_fx(self.fx())
        for p in PINS:
            self.assertEqual(rows[p][1], 'PASS', rows[p])
        for c in CONTROLS:
            self.assertEqual(rows[c][1], 'CAUGHT', rows[c])
        self.assertTrue(run['encrypted'])
        self.assertTrue(all(m['stored'] for m in run['maps'].values()))
        self.assertEqual(code, 0)

    def test_the_stored_bytes_are_judged_and_the_plaintext_figure_is_info_beside_them(self):
        keep = eff_check.RATIO_LIMIT
        rows, _, _, _ = run_fx(self.fx())
        u, lv, crypto = (int(rows[n][2]) for n in ('u_total', 'l_total', 'u_crypto'))
        # Three commits: two segments each with one tag, and a refs swap's 48 bytes; nothing for nodes and commits.
        self.assertEqual(crypto, 3 * (2 * 16 + 48))
        self.assertEqual(rows['ratio_window'][2], f'{u / lv:.3f}')
        self.assertEqual(rows['ratio_window_plain'][1:3], ('INFO', f'{(u - crypto) / lv:.3f}'))
        try:
            # Between the two: the stored bytes are over it and the plaintext ones under it.
            eff_check.RATIO_LIMIT = (u - crypto / 2) / lv
            rows, _, code, _ = run_fx(self.fx())
        finally:
            eff_check.RATIO_LIMIT = keep
        self.assertEqual((rows['ratio_window'][1], rows['ratio_window_plain'][1], code), ('FAIL', 'INFO', 1))

    def test_a_plain_run_has_no_plaintext_figure(self):
        rows, _, _, run = run_fx(base())
        self.assertFalse(run['encrypted'])
        self.assertNotIn('ratio_window_plain', rows)
        self.assertNotIn('u_crypto', rows)

    def test_segment_bytes_under_the_maps_data_fail(self):
        fx = self.fx()
        fx.map_override[hx(3)] = self.map_text(3 * SEG_LEN, [SEG_LEN, SEG_LEN])
        self.assertIn('> segments', self.fails(fx, 'map_within_segments'))

    def test_segment_bytes_under_map_data_bytes_alone_fail(self):
        for make in (self.fx, base):
            fx = make()
            fx.map_override[hx(3)] = self.map_text(SEG_LEN, [SEG_LEN, SEG_LEN], map_data=2 * SEG_LEN + 1,
                                                   label=fx.encrypted)
            self.assertIn('> segments', self.fails(fx, 'map_within_segments'))

    def test_map_data_bytes_that_is_not_the_sum_of_the_data_runs_fails(self):
        for make in (self.fx, base):
            for n in (SEG_LEN - 1, SEG_LEN + 1):
                fx = make()
                fx.map_override[hx(3)] = self.map_text(SEG_LEN, [SEG_LEN, SEG_LEN], map_data=n, label=fx.encrypted)
                self.assertIn(f'map_data_bytes {n}, its data runs {SEG_LEN}', self.fails(fx, 'map_within_segments'))

    def test_data_within_the_stored_bytes_and_past_their_plaintext_fails(self):
        fx = self.fx()
        fx.map_override[hx(3)] = self.map_text(2 * (SEG_LEN - 16) + 1, [SEG_LEN, SEG_LEN])
        self.assertIn('the plaintext 131040', self.fails(fx, 'map_within_segments'))
        # The same map of a plain volume holds: its segments' bytes are plaintext.
        fx = base()
        fx.map_override[hx(3)] = self.map_text(2 * (SEG_LEN - 16) + 1, [SEG_LEN, SEG_LEN], label=False)
        self.assertEqual(run_fx(fx)[0]['map_within_segments'][1], 'PASS')

    def test_a_stored_length_no_plaintext_gives_fails(self):
        fx = self.fx()
        fx.map_override[hx(3)] = self.map_text(4096, [SEG_LEN + 16 + 16, SEG_LEN])
        self.assertIn('no sealed plaintext', self.fails(fx, 'map_within_segments'))

    def test_the_line_beside_a_plain_status_is_the_rigs_error(self):
        fx = base()
        fx.labelled = True
        self.rig_error(fx, 'says the volume is plain')

    def test_an_encrypted_status_with_a_map_without_the_line_is_the_rigs_error(self):
        fx = self.fx()
        fx.labelled = False
        self.rig_error(fx, 'lacks the line segment_bytes stored')

    def test_the_line_is_read_once_and_in_that_word_alone(self):
        text = self.map_text(4096, [SEG_LEN])
        self.assertTrue(eff_check.parse_map(text)['stored'])
        self.assertFalse(eff_check.parse_map(self.map_text(4096, [SEG_LEN], label=False))['stored'])
        for bad in (text + 'segment_bytes\tstored\n', text.replace('\tstored', '\tplain'),
                    text.replace('\tstored', ''), text.replace('\tstored', '\tstored\t1')):
            with self.assertRaises(eff_check.RigError):
                eff_check.parse_map(bad)

    def test_plain_len_is_the_formats(self):
        # frames.rs: n + 16 x ceil(n / 64 KiB) stored.
        for n in (0, 1, 4096, SEG_LEN - 1, SEG_LEN, SEG_LEN + 1, 8 << 20, (8 << 20) + 4096):
            stored = n + 16 * -(-n // SEG_LEN)
            self.assertEqual(eff_check.plain_len(stored), n)
        for stored in (-1, 1, 16, SEG_LEN + 16 + 1, SEG_LEN + 16 + 16):
            self.assertIsNone(eff_check.plain_len(stored), stored)

    def test_crypto_bytes_by_kind(self):
        for key, stored, want in (('seg/S', 2 * (SEG_LEN + 16), 32), ('seg/S', 16, 16), ('refs', 300, 48),
                                  ('snap/S', 200, 48), ('skyzfs/manifest/S', 900, 56), ('node/n', 4096, 0),
                                  ('commit/c', 500, 0), ('sb/0', 4096, 0)):
            self.assertEqual(eff_check.crypto_bytes(P + key, P, stored), want, key)
        self.assertEqual(eff_check.crypto_bytes('other/seg/S', P, 100), 0)


if __name__ == '__main__':
    unittest.main()
