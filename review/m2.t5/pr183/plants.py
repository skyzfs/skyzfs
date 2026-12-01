"""Plants in #183's new clauses, one at a time, each in a copy of
tests/kernel (and tests/lib); the test aimed at it is run.
Usage: python3 -I plants.py TESTS_DIR [TMP]"""
import os
import shutil
import subprocess
import sys
import tempfile

SRC = sys.argv[1]
TMP = sys.argv[2] if len(sys.argv) > 2 else None
R, A, P, REC = 'agent_retain_check.py', 'agent_check.py', 'publish_check.py', 'agent-record.sh'
TR, TA, TP, TREC = 'test_agent_retain_check.py', 'test_agent_check.py', 'test_publish_check_main.py', 'test_agent_record.sh'
M = [
    ('BASE', R, None, None, TR),
    ('BASE', A, None, None, TA),
    ('BASE', P, None, None, TP),
    ('BASE', REC, None, None, TREC),
    # F1: premise_S_held
    ('S premise: no due check', R, "        for t, after in ((names[0], names[1]), (names[1], names[2])):",
     "        for t, after in ():", TR),
    ('S premise: t2 only', R, "        for t, after in ((names[0], names[1]), (names[1], names[2])):",
     "        for t, after in ((names[1], names[2]),):", TR),
    ('S premise: t1 only', R, "        for t, after in ((names[0], names[1]), (names[1], names[2])):",
     "        for t, after in ((names[0], names[1]),):", TR),
    ('S premise: due one round early', R, "if released.isdigit() and when[after] + 1 > int(released):",
     "if released.isdigit() and when[after] > int(released):", TR),
    ('S premise: due one round late', R, "if released.isdigit() and when[after] + 1 > int(released):",
     "if released.isdigit() and when[after] + 2 > int(released):", TR),
    ('S premise: 2 names enough', R, "    if len(names) < 3:\n", "    if len(names) < 2:\n", TR),
    # G1: judge_young
    ('young: lines unread', R, "    bad += [f\"it said: {ln['kind']} {t}\" for ln in young if ln.get('name') == t]\n", "", TR),
    ('young: record unread', R, "    if t not in yd['abandoned']:\n        bad.append", "    if False:\n        bad.append", TR),
    ('young: count unread', R, "    if m and len(left) != int(m[1]):", "    if False:", TR),
    ('young: one round enough', R, "    bad = [] if n >= 2 else [f'{n} rounds, not 2']", "    bad = [] if n >= 1 else [f'{n} rounds, not 2']", TR),
    ('young: missing run passes', R, "[] if young is not None else\n", "[] if True else\n", TR),
    ('young: not called', R, "        judge_young(c, k, j, t, g)\n", "", TR),
    # G2: looked_first
    ('look: order unchecked', R, "        if look is not None and dest is not None and dest < look:", "        if False:", TR),
    ('look: before side counts', R, "look = pts.index(('look-given-up', 'after')) if ('look-given-up', 'after') in pts else None",
     "look = pts.index(('look-given-up', 'before')) if ('look-given-up', 'before') in pts else None", TR),
    ('look: any name', R, "pts = [(e, side) for _, e, side, n in read_trace(c.text('trace.tsv')) if n == t]",
     "pts = [(e, side) for _, e, side, n in read_trace(c.text('trace.tsv'))]", TR),
    ('look: no destroy ok', R, "+ (\n            ['no destroy-member of it in the trace'] if dest is None else [])", "+ (\n            [])", TR),
    ('look: no look ok', R, "bad = (['no look-given-up of it in the trace'] if look is None else [])", "bad = ([])", TR),
    ('trace: any line read', R, "        if len(f) != 4 or not f[0].isdigit() or f[2] not in ('before', 'after'):\n            raise",
     "        if len(f) != 4:\n            continue\n        if False:\n            raise", TR),
    # K GUIDs (95f1b01)
    ('K others: GUIDs not numbers', R, "    elif not all(g.isdigit() for g in (others[0][3], others[1][2], others[1][3])):",
     "    elif False:", TR),
    ('K others: late GUID unchecked', R, "for g in (others[0][3], others[1][2], others[1][3])", "for g in (others[1][2], others[1][3])", TR),
    # pin_retire_lines strict
    ('retire lines: no commit ok', P, "                bad.append(f'{t} {a}: names no commit (a daemon from before M2.7b-2)')\n", "", TP),
    # pin_R-rewind_first_ask_accepted
    ('first ask: mark unchecked', A, "    if ask[0] <= mark:", "    if False:", TA),
    ('first ask: at the mark ok', A, "    if ask[0] <= mark:", "    if ask[0] < mark:", TA),
    ('first ask: answer unchecked', A, "    if answer != 'accepted':", "    if False:", TA),
    ('first ask: refusals unchecked', A, "    if nref:\n        bad.append(f'{nref} asks", "    if False:\n        bad.append(f'{nref} asks", TA),
    ('first ask: no mark ok', A, "        return ['the cuts answer has no rewound= (a daemon of control protocol 2)']", "        return []", TA),
    ('first ask: last ask read', A, "                return ln['result'].partition(' ')[2]\n    return None\n\n\ndef judge_first_ask",
     "                got = ln['result'].partition(' ')[2]\n    return locals().get('got')\n\n\ndef judge_first_ask", TA),
    ('first ask: pin not put', A, "            holds(f'pin_{cid}_first_ask_accepted', judge_first_ask(ask, answer, mark, nref), 'server',",
     "            (lambda *a: None)(f'pin_{cid}_first_ask_accepted', judge_first_ask(ask, answer, mark, nref), 'server',", TA),
    # recorder
    ('rec S: no wait for retired', REC, "    astamp publish 120 '^retired ' || true\n", "", TREC),
    ('rec S: wait bound 12', REC, "    astamp publish 120 '^retired ' || true\n", "    astamp publish 12 '^retired ' || true\n", TREC),
    ('rec A: young for both', REC, "    if [ \"${CDIR##*/}\" = A-members ]; then", "    if true; then", TREC),
    ('rec A: young not run', REC, "    if [ \"${CDIR##*/}\" = A-members ]; then", "    if false; then", TREC),
    ('rec A: young with 5 s', REC, "        abg young run --every-s \"$RUN_EVERY\"\n", "        abg young run --every-s \"$RUN_EVERY\" --abandoned-keep-s 5\n", TREC),
    ('rec A: young one round', REC, "        run_rounds_then_term young 2\n", "        run_rounds_then_term young 1\n", TREC),
    ('rec A: young snaps not read', REC, "        rt_snaps young-snaps\n", "", TREC),
    ('rec A: young dump not read', REC, "        adump young-dump\n", "", TREC),
    ('rec A: run not traced', REC, " --abandoned-keep-s 5 --trace-points \"$CDIR/trace.tsv\"\n", " --abandoned-keep-s 5\n", TREC),
    ('rec K: g0 unchecked', REC, "    case $g0 in\n        '' | *[!0-9]*) rig_error", "    case $g0 in\n        x) rig_error", TREC),
    ('rec K: g0 only empty', REC, "        '' | *[!0-9]*) rig_error", "        '') rig_error", TREC),
]
for name, f, old, new, test in M:
    d = tempfile.mkdtemp(prefix='p183', dir=TMP)
    shutil.copytree(os.path.join(SRC, 'kernel'), os.path.join(d, 'tests', 'kernel'))
    shutil.copytree(os.path.join(SRC, 'lib'), os.path.join(d, 'tests', 'lib'))
    # test_agent_check.py reads the engine's effects from the agent's source.
    shutil.copytree(os.path.join(SRC, '..', 'crates', 'skyzfs-agent', 'src'),
                    os.path.join(d, 'crates', 'skyzfs-agent', 'src'))
    k = os.path.join(d, 'tests', 'kernel')
    p = os.path.join(k, f)
    s = open(p).read()
    n = 1 if old is None else s.count(old)
    if n != 1:
        print(f'PLANT-ERROR {name}: count={n}', flush=True)
        shutil.rmtree(d)
        continue
    if old is not None:
        open(p, 'w').write(s.replace(old, new))
    cmd = ['bash', os.path.join(k, test)] if test.endswith('.sh') else [sys.executable, '-I', os.path.join(k, test)]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=900)
    if test.endswith('.sh'):
        fl = [ln for ln in r.stdout.splitlines() if ln.startswith(('FAIL', 'not ok'))]
    else:
        fl = [ln.split(' ')[1] for ln in r.stderr.splitlines() if ln.startswith(('FAIL:', 'ERROR:'))]
    if old is None:
        print(f"{'passes' if r.returncode == 0 else 'BASE-FAILS'} BASE {f} ({test})", flush=True)
    else:
        print(('caught ' if r.returncode else 'MISSED ') + f'{name} [{f}]' + (': ' + ' | '.join(fl[:3])[:140] if fl else ''), flush=True)
    shutil.rmtree(d)
