"""#183's G1 and G2: what a broken agent leaves in A-members, judged.
Usage: python3 -I g.py TESTS_KERNEL_DIR"""
import importlib
import sys

sys.path.insert(0, sys.argv[1])
t = importlib.import_module('test_agent_retain_check')
POOL = 'skzcut'


def at_once(m):
    # retain_given_up's `past` always true: young's round 1 looks m1 up,
    # destroys its members and says `retired m1`; the 5 s run then has
    # nothing of m1 (no line, no point).
    a = m['A-members']
    a['runs']['young'][0] = [('retired', 'm1'), ('snap', 'my1')]
    a['runs']['run'][1] = [('snap', 'm3')]
    a['files']['young-dump.txt'] = 'volume ab\n'
    a['files']['young-snaps.txt'] = t.snaps_text(['my1', 'my2'])
    a['files']['trace.tsv'] = t.trace_text([('take', 'after', 'm1'), ('taken', 'before', 'm1'), ('taken', 'after', 'm1')])


def at_once_silent(m):
    # As at_once, with no line said (a destroy that drops the name quietly).
    at_once(m)
    m['A-members']['runs']['young'][0] = [('snap', 'my1')]


def no_look(m):
    # Due::Destroy's look skipped: the run destroys m1's members at once.
    m['A-members']['files']['trace.tsv'] = t.trace_text(
        [('take', 'after', 'm1'), ('taken', 'before', 'm1'), ('taken', 'after', 'm1')]
        + [('destroy-member', s, 'm1') for _ in range(4) for s in ('before', 'after')])


def look_after(m):
    m['A-members']['files']['trace.tsv'] = t.trace_text(
        [('destroy-member', s, 'm1') for _ in range(4) for s in ('before', 'after')]
        + [('look-given-up', s, 'm1') for s in ('before', 'after')])


for label, ch in (('destroys at once, said', at_once), ('destroys at once, silently', at_once_silent),
                  ('destroys with no look', no_look), ('looks after the destroys', look_after)):
    st, v, d = t.run(ch)
    bad = {k: (x, d[k][:160]) for k, x in v.items() if x not in ('ok', 'INFO', 'CAUGHT')}
    print(f'{label}: exit {st}')
    for k, (x, det) in bad.items():
        print(f'    {k} {x}: {det}')
