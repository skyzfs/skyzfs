"""Z's judge on the lines of correct and broken agents (the test's
model: w1..w4 published at --keep 60, run2's rounds, then the run that
retires them). Usage: python3 -I z.py TESTS_KERNEL_DIR"""
import importlib
import sys

sys.path.insert(0, sys.argv[1])
t = importlib.import_module('test_agent_retain_check')
MARK = t.MARK


def down(answers, rounds2=3):
    def ch(m):
        m['Z']['runs']['run2'] = [[] for _ in range(rounds2)]
        m['Z']['retires'] = ([(MARK, 'freeze-Z')] + answers + [(MARK, 'thaw-Z')]
                             + [(x, 'retired') for x in ('w1', 'w2', 'w3', 'w4')])
    return ch


S = 'refused store'
ALL3 = [('w1', S), ('w2', S), ('w3', S)]
CASES = [
    ('correct: one a round, the round after TERM asks none (tip)', down([('w1', S)] * 3, 4)),
    ('correct: one a round, the round after TERM asks one', down([('w1', S)] * 4, 4)),
    ('correct: no-answer in round 2 (silent), store otherwise', down([('w1', S), ('w1', 'refused no-answer'), ('w1', S)], 3)),
    ('before #182: every name each round, one in the round after TERM (control)', down(ALL3 * 3 + [('w1', S)], 4)),
    ('store does not end the retires (only stopped does)', down(ALL3 * 3, 4)),
    ('broken: the flag never reset (round 1 asks one, then none)', down([('w1', S)], 4)),
    ('broken: the flag reset every other round', down([('w1', S), ('w1', S)], 4)),
    ('correct, the uploader ended in round 2 (`ended` sets no flag)',
     down([('w1', S)] + [('w1', 'refused ended'), ('w2', 'refused ended'), ('w3', 'refused ended')] * 2, 3)),
    ('every answer no-answer: before #182 asks one a round too', down([('w1', 'refused no-answer')] * 3, 3)),
    ('before #182, rounds 1-3 no-answer, the round after TERM refused store', down([('w1', 'refused no-answer')] * 3 + [('w1', S)], 4)),
]
for label, ch in CASES:
    st, v, d = t.run(ch)
    bad = {k: (x, d[k][:160]) for k, x in v.items() if x not in ('ok', 'INFO', 'CAUGHT')}
    print(f'{label}: exit {st}; obs_Z_down: {d.get("obs_Z_down", "-")[9:]}')
    for k, (x, det) in bad.items():
        print(f'    {k} {x}: {det}')
