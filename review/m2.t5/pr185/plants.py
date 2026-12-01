"""Plants in #185's new clauses, one at a time, each in a copy of
tests/kernel (and tests/lib, and the agent's source that
test_agent_check.py reads); the test aimed at it is run.
Usage: python3 -I plants.py TESTS_DIR [TMP]"""
import os
import shutil
import subprocess
import sys
import tempfile

SRC = sys.argv[1]
TMP = sys.argv[2] if len(sys.argv) > 2 else None
R, REC = 'agent_retain_check.py', 'agent-record.sh'
TR, TREC = 'test_agent_retain_check.py', 'test_agent_record.sh'
WIN = "fz is not None and tz is not None and fz <= ns <= tz]"
M = [
    ('BASE', R, None, None, TR),
    ('BASE', REC, None, None, TREC),
    # Z's judge
    ('Z: window open after thaw', R, WIN, "fz is not None and tz is not None and fz <= ns]", TR),
    ('Z: window open before freeze', R, WIN, "fz is not None and tz is not None and ns <= tz]", TR),
    ('Z: window all lines', R, WIN, "True]", TR),
    ('Z: one extra a run allowed', R, "[] if len(down) <= rounds2 else", "[] if len(down) <= rounds2 + 1 else", TR),
    ('Z: fewer than rounds', R, "[] if len(down) <= rounds2 else", "[] if len(down) < rounds2 else", TR),
    ('Z: count unchecked', R, "[] if len(down) <= rounds2 else", "[] if True else", TR),
    ('Z: rounds of the last run', R, "    rounds2 = len(named(run2, 'round'))\n",
     "    rounds2 = len(named(k['out'].get('run', []), 'round'))\n", TR),
    ('Z: rounds of the whole case', R, "    rounds2 = len(named(run2, 'round'))\n",
     "    rounds2 = len(named(k['lines'], 'round'))\n", TR),
    ('Z: premise refusal unchecked', R, "    if not pbad and not any(a in REFUSING for _, a in down):",
     "    if False:", TR),
    ('Z: premise every line refusing', R, "    if not pbad and not any(a in REFUSING for _, a in down):",
     "    if not pbad and not all(a in REFUSING for _, a in down):", TR),
    ('Z: REFUSING without store', R, "REFUSING = ('refused stopped', 'refused store')", "REFUSING = ('refused stopped',)", TR),
    ('Z: REFUSING without stopped', R, "REFUSING = ('refused stopped', 'refused store')", "REFUSING = ('refused store',)", TR),
    ('Z: premise marks unchecked', R, "    if fz is None or tz is None:\n        pbad.append", "    if False:\n        pbad.append", TR),
    ('Z: premise 3 names enough', R, "if len(n1) >= 4 else", "if len(n1) >= 3 else", TR),
    ('Z: premise 1 round enough', R, "    if rounds2 < 2:\n", "    if rounds2 < 1:\n", TR),
    ('Z: gone while down ok', R, "for t, a in down if a in ('retired', 'gone')]", "for t, a in down if a in ('retired',)]", TR),
    ('Z: retired while down ok', R, "for t, a in down if a in ('retired', 'gone')]", "for t, a in down if a in ('gone',)]", TR),
    ('Z: run2 retired unchecked', R, "    bad += [f\"run2 said {ln['name']} retired\" for ln in named(run2, 'retired')]\n", "", TR),
    ('Z: retired_after keep 2', R, "    want = due_retired(k['lines'], 1)\n    j.holds('pin_Z_retired_after'",
     "    want = due_retired(k['lines'], 2)\n    j.holds('pin_Z_retired_after'", TR),
    ('Z: retired_after unchecked', R, "    j.holds('pin_Z_retired_after', judge_retired_once(k['lines'], want), 'server',",
     "    j.holds('pin_Z_retired_after', [], 'server',", TR),
    ('Z: common pins not judged', R, "    judge_common('Z', k, j)\n", "", TR),
    ('Z: marks not handed on', R, "            k['marks'] = marks\n", "            k['marks'] = {}\n", TR),
    ('Z: names unfiltered', R, "            for r in [publish_check.retire_line(ln['result'])] if r[0] in names]",
     "            for r in [publish_check.retire_line(ln['result'])]]", TR),
    ('Z: last mark of a name wins -> first', R, "    marks = {m: ns for ns, m in cut_daemon_check.read_marks(text_of('marks.tsv', need=False))}",
     "    marks = {m: ns for ns, m in reversed(cut_daemon_check.read_marks(text_of('marks.tsv', need=False)))}", TR),
    # pin_S_rounds_held (F1a)
    ('S held: round 1 counted', R, "if 1 < ln['round'] <= rel and not ln['ok']]", "if 0 < ln['round'] <= rel and not ln['ok']]", TR),
    ('S held: release round left out', R, "if 1 < ln['round'] <= rel and not ln['ok']]", "if 1 < ln['round'] < rel and not ln['ok']]", TR),
    ('S held: round after release counted', R, "if 1 < ln['round'] <= rel and not ln['ok']]", "if 1 < ln['round'] <= rel + 1 and not ln['ok']]", TR),
    ('S held: ok unread', R, "if 1 < ln['round'] <= rel and not ln['ok']]", "if 1 < ln['round'] <= rel and False]", TR),
    ('S held: pin always ok', R, "    j.holds('pin_S_rounds_held', [f\"round {', '.join(map(str, failed))} failed while {t1} was held\"] if failed\n            else []",
     "    j.holds('pin_S_rounds_held', []", TR),
    ('S premise: slip judged after a failed round', R, "            if not failed and released.isdigit() and when[after] + 1 > int(released):",
     "            if released.isdigit() and when[after] + 1 > int(released):", TR),
    ('read_out: ok always', R, "'ok': m.group(2) == 'ok',", "'ok': True,", TR),
    # N5, N3, N4
    ('young: dump status unread', R, "    if rc != '0':\n        bad.append", "    if False:\n        bad.append", TR),
    ('young: dump status and record both said', R, "    elif t not in yd['abandoned']:", "    if t not in yd['abandoned']:", TR),
    ('trace: side unchecked', R, "f[2] not in ('before', 'after')", "False", TR),
    ('K others: late GUID unchecked', R, "for g in (others[0][3], others[1][2], others[1][3])", "for g in (others[1][2], others[1][3])", TR),
    # The recorder: F1b, Z, G1r
    ('rec S: no wait for the round', REC, "        [ -z \"$r\" ] || await_rounds publish \"$r\" 60 || true\n", "", TREC),
    ('rec S: the round before', REC, "/^retired /{ print n + 1; exit }", "/^retired /{ print n; exit }", TREC),
    ('rec S: wait 600', REC, "await_rounds publish \"$r\" 60 || true", "await_rounds publish \"$r\" 600 || true", TREC),
    ('rec S: wait for one round more', REC, "/^retired /{ print n + 1; exit }", "/^retired /{ print n + 2; exit }", TREC),
    ('rec Z: not run', REC, "    rcase Z storedown\n", "", TREC),
    ('rec Z: run2 between rounds', REC, "    rounds_then_term run2 3\n", "    run_rounds_then_term run2 3\n", TREC),
    ('rec Z: no freeze', REC, "    run_rounds_then_term publish 4\n    freeze\n", "    run_rounds_then_term publish 4\n", TREC),
    ('rec Z: keep 60 in run2', REC, "    abg run2 run --every-s \"$RUN_EVERY\" --keep 1\n    rounds_then_term",
     "    abg run2 run --every-s \"$RUN_EVERY\" --keep 60\n    rounds_then_term", TREC),
    ('rec rtt: no SIGTERM', REC, "    kill -TERM \"$AGENT_PID\" 2>/dev/null || true\n    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.term-at\"\n    await_agent \"$1\" 60\n    await_rounds \"$1\" 1000000 0",
     "    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.term-at\"\n    await_agent \"$1\" 60\n    await_rounds \"$1\" 1000000 0", TREC),
    ('rec rtt: no verdict', REC, "        verdict rounds \"the run printed $(rt_rounds \"$1\") round lines, not $2: $(tail -n 2 \"$CDIR/$1.err\")\"\n    fi\n    kill -TERM",
     "        :\n    fi\n    kill -TERM", TREC),
    ('rec rtt: no end awaited', REC, "    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.term-at\"\n    await_agent \"$1\" 60\n    await_rounds \"$1\" 1000000 0",
     "    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.term-at\"\n    await_rounds \"$1\" 1000000 0", TREC),
    ('rec rtt: unbounded rounds', REC, "    if ! await_rounds \"$1\" \"$2\" $((120 * $2)); then", "    if ! await_rounds \"$1\" \"$2\" 1000000000; then", TREC),
    ('rec young: default keep', REC, "        abg young run --every-s \"$RUN_EVERY\" --abandoned-keep-s 3600\n", "        abg young run --every-s \"$RUN_EVERY\"\n", TREC),
]
only = os.environ.get('ONLY')
for name, f, old, new, test in M:
    if only and only not in name:
        continue
    d = tempfile.mkdtemp(prefix='p185', dir=TMP)
    shutil.copytree(os.path.join(SRC, 'kernel'), os.path.join(d, 'tests', 'kernel'))
    shutil.copytree(os.path.join(SRC, 'lib'), os.path.join(d, 'tests', 'lib'))
    shutil.copytree(os.path.join(SRC, '..', 'crates', 'skyzfs-agent', 'src'),
                    os.path.join(d, 'crates', 'skyzfs-agent', 'src'))
    k = os.path.join(d, 'tests', 'kernel')
    p = os.path.join(k, f)
    with open(p) as fh:
        s = fh.read()
    n = 1 if old is None else s.count(old)
    if n != 1:
        print(f'PLANT-ERROR {name}: count={n}', flush=True)
        shutil.rmtree(d)
        continue
    if old is not None:
        with open(p, 'w') as fh:
            fh.write(s.replace(old, new))
    cmd = ['bash', os.path.join(k, test)] if test.endswith('.sh') else [sys.executable, '-I', os.path.join(k, test)]
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=900)
    if test.endswith('.sh'):
        fl = [ln for ln in r.stdout.splitlines() if ln.startswith(('FAIL', 'not ok'))]
    else:
        fl = [ln.split(' ')[1] for ln in r.stderr.splitlines() if ln.startswith(('FAIL:', 'ERROR:'))]
    if old is None:
        print(f"{'passes' if r.returncode == 0 else 'BASE-FAILS'} BASE {f} ({test})", flush=True)
    else:
        print(('caught ' if r.returncode else 'MISSED ') + f'{name} [{f}]' + (': ' + ' | '.join(fl[:3])[:160] if fl else ''), flush=True)
    shutil.rmtree(d)
