"""#183's F1a and F1b at #185's head: S judged on inputs a correct agent
and some broken ones can leave. Usage: python3 -I f1.py TESTS_KERNEL_DIR"""
import importlib
import sys

sys.path.insert(0, sys.argv[1])
t = importlib.import_module('test_agent_retain_check')


def scen(publish, kept, retired, released, dump_pub=('s3', 's4')):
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


F = ('failed',)
# #183's F1a agent: a refused destroy taken for an error; every round
# while held fails, retires nothing after the stuck name and settles
# nothing; astamp times out, the hold goes after round 16.
stalled_failed = ([[sn('s1')], [sn('s2')]] + [[F] for _ in range(3, 17)]
                  + [[r('s1'), sn('s3')], [r('s2'), sn('s4')], [r('s3'), sn('s5')]])
# The same with the base recorder's release after round 4.
stalled_failed4 = ([[sn('s1')], [sn('s2')], [F], [F]]
                   + [[r('s1'), sn('s3')], [r('s2'), sn('s4')], [r('s3'), sn('s5')]])
# A broken agent whose stuck name stalls the settles while its rounds
# read ok (its retention eats the tick, so the settle ends Unsettled,
# which a round does not count as failed).
stalled_ok = ([[sn('s1')], [sn('s2')]] + [[] for _ in range(3, 17)]
              + [[r('s1'), sn('s3')], [r('s2'), sn('s4')], [r('s3'), sn('s5')]])
# A correct agent whose round 3 settled s3 in round 4: s2 due in round 5,
# retired there; with F1b the hold stays until round 5's line.
slip3 = [[sn('s1')], [sn('s2')], [], [sn('s3'), sn('s4')], [r('s2'), r('s3'), sn('s5')],
         [r('s1'), r('s4'), sn('s6')], [r('s5'), sn('s7')]]
# A correct agent, one round failed while held for a reason of the rig's
# (a begin that failed: no publish that round), nothing else wrong.
onefail = [[sn('s1')], [sn('s2')], [sn('s3'), F], [r('s2'), sn('s4')], [r('s1'), r('s3'), sn('s5')],
           [r('s4'), sn('s6')], [r('s5'), sn('s7')]]

CASES = [
    ('broken (F1a): rounds fail while held, released 16', scen(stalled_failed, ['s4', 's5'], ['s1', 's2', 's3'], 16, ('s2',))),
    ('broken (F1a): rounds fail while held, released 4', scen(stalled_failed4, ['s4', 's5'], ['s1', 's2', 's3'], 4, ('s2',))),
    ('broken: settles stalled with rounds ok, released 16', scen(stalled_ok, ['s4', 's5'], ['s1', 's2', 's3'], 16, ('s2',))),
    ('correct, round 3 slipped, released 4 (F1b race lost)', scen(slip3, ['s6', 's7'], ['s1', 's2', 's3', 's4', 's5'], 4, ('s4', 's5'))),
    ('correct, round 3 slipped, released 5 (F1b waits for round 5)', scen(slip3, ['s6', 's7'], ['s1', 's2', 's3', 's4', 's5'], 5, ('s4', 's5'))),
    ('correct, round 3 failed while held for the rig, released 4', scen(onefail, ['s6', 's7'], ['s1', 's2', 's3', 's4', 's5'], 4, ('s3', 's4'))),
]
for label, ch in CASES:
    st, v, d = t.run(ch)
    bad = {k: (x, d[k][:150]) for k, x in v.items() if x not in ('ok', 'INFO', 'CAUGHT')}
    print(f'{label}: exit {st}')
    for k, (x, det) in bad.items():
        print(f'    {k} {x}: {det}')
