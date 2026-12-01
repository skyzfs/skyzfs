"""#183's F1 fix: S judged on inputs a correct agent (and some broken
ones) can leave. Usage: python3 -I f1.py TESTS_KERNEL_DIR"""
import importlib
import sys

sys.path.insert(0, sys.argv[1])
t = importlib.import_module('test_agent_retain_check')

S = 's'


def scen(publish, kept, retired, released, dump_pub=('s3', 's4'), extra_err=''):
    def ch(m):
        c = m['S']
        c['runs']['publish'] = publish
        c['kept'], c['retired'] = kept, retired
        c['retires'] = [(x, 'retired') for x in retired]
        c['files']['released.rounds'] = f'{released}\n'
        c['files']['stuck-dump.txt'] = 'volume ab\nenrolled skzcut pool_guid=1 leaf_guid=2\n' + ''.join(
            f'published {x} commit={t.commit_of(x)} group=9 members=4 at_ms=3 retire=-\n' for x in dump_pub
        ) + 'stuck s1 members=4 at_ms=2\n'
        c['files']['stuck-snaps.txt'] = t.snaps_text(list(dump_pub), [('skzcut@s1', '11'), ('skzcut/c1@s1', '12')])
    return ch


def r(x):
    return ('retired', x)


def sn(x):
    return ('snap', x)


# A correct agent whose round 3 settled s3 in round 4: s2 due in round 5,
# retired there; the rig's astamp returns on `retired s2` mid-round 5.
slip3 = [[sn('s1')], [sn('s2')], [], [sn('s3'), sn('s4')], [r('s2'), r('s3'), sn('s5')],
         [r('s1'), r('s4'), sn('s6')], [r('s5'), sn('s7')]]
# Round 2 settled s2 in round 3: s1 and s2 both due in round 4.
slip2 = [[sn('s1')], [], [sn('s2'), sn('s3')], [r('s2'), sn('s4')], [r('s1'), r('s3'), sn('s5')],
         [r('s4'), sn('s6')]]
# Two slips: s2 in round 3, s3 in round 4.
slip23 = [[sn('s1')], [], [sn('s2')], [sn('s3'), sn('s4')], [r('s2'), r('s3'), sn('s5')],
          [r('s1'), r('s4'), sn('s6')], [r('s5'), sn('s7')]]
# A broken agent keeping N+2 (each retire a round late), no slip.
late = [[sn('s1')], [sn('s2')], [sn('s3')], [sn('s4')], [r('s2'), sn('s5')],
        [r('s1'), r('s3'), sn('s6')], [r('s4'), sn('s7')]]
# A broken agent where the stuck name holds up the others: nothing
# retired while held; astamp times out after 12 rounds (released 16).
blocked = [[sn(f's{i}')] for i in range(1, 17)] + [[r('s1')] + [r(f's{i}') for i in range(2, 16)] + [sn('s17')]]

# A broken agent whose stuck name holds up its whole round while held:
# no retire of the others and no settle (rounds 3 to 16 print nothing
# but their round line); astamp times out, the hold goes after round 16,
# and every name after s2 is printed after the release.
stalled = ([[sn('s1')], [sn('s2')]] + [[] for _ in range(3, 17)]
           + [[r('s1'), sn('s3')], [r('s2'), sn('s4')], [r('s3'), sn('s5')]])
# The same agent as the base's recorder drove it (release after round 4).
stalled4 = ([[sn('s1')], [sn('s2')], [], []]
            + [[r('s1'), sn('s3')], [r('s2'), sn('s4')], [r('s3'), sn('s5')]])

CASES = [
    ('broken: stuck name stalls its rounds (no retires, no settles), released 16', scen(stalled, ['s4', 's5'], ['s1', 's2', 's3'], 16, ('s2',))),
    ('broken: the same, released 4 (the base recorder)', scen(stalled4, ['s4', 's5'], ['s1', 's2', 's3'], 4, ('s2',))),
    ('correct, round 3 slipped, released counted before round 5 line', scen(slip3, ['s6', 's7'], ['s1', 's2', 's3', 's4', 's5'], 4, ('s4', 's5'))),
    ('correct, round 3 slipped, released counted after round 5 line', scen(slip3, ['s6', 's7'], ['s1', 's2', 's3', 's4', 's5'], 5, ('s4', 's5'))),
    ('correct, round 2 slipped (s1, s2 due in round 4)', scen(slip2, ['s5', 's6'], ['s1', 's2', 's3', 's4'], 4)),
    ('correct, rounds 2 and 3 slipped, released 4', scen(slip23, ['s6', 's7'], ['s1', 's2', 's3', 's4', 's5'], 4, ('s4', 's5'))),
    ('correct, rounds 2 and 3 slipped, released 5', scen(slip23, ['s6', 's7'], ['s1', 's2', 's3', 's4', 's5'], 5, ('s4', 's5'))),
    ('broken: keeps N+2, astamp returns mid-round 5, released 4', scen(late, ['s5', 's6', 's7'], ['s1', 's2', 's3', 's4'], 4, ('s3', 's4'))),
    ('broken: keeps N+2, released 5', scen(late, ['s5', 's6', 's7'], ['s1', 's2', 's3', 's4'], 5, ('s3', 's4'))),
    ('broken: stuck name blocks the others, released 16', scen(blocked, ['s16', 's17'], ['s1'] + [f's{i}' for i in range(2, 16)], 16, [f's{i}' for i in range(2, 17)])),
]
for label, ch in CASES:
    st, v, d = t.run(ch)
    bad = {k: (x, d[k][:150]) for k, x in v.items() if x not in ('ok', 'INFO', 'CAUGHT')}
    print(f'{label}: exit {st}')
    for k, (x, det) in bad.items():
        print(f'    {k} {x}: {det}')
