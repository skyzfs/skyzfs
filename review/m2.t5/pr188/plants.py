"""Plants in #188's new clauses, one at a time, each in a copy of
tests/kernel and tests/lib; the test aimed at it is run.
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
M = [
    ('BASE', R, None, None, TR),
    ('BASE', REC, None, None, TREC),
    # judge_forgotten
    ('forgotten: line a prefix', R, "    if out != want:\n", "    if not out.startswith(want):\n", TR),
    ('forgotten: line unchecked', R, "    if out != want:\n", "    if False:\n", TR),
    ('forgotten: commit not in the line', R, "    want = f'forgotten {t} (stopped other; commit={commit}; {FORGOTTEN_BY_A_PERSON})\\n'",
     "    want = f'forgotten {t} (stopped other; commit={out.split(\"commit=\")[-1][:64] if \"commit=\" in out else commit}; {FORGOTTEN_BY_A_PERSON})\\n'", TR),
    ('forgotten: rc 1 too', R, "    bad = [] if rc == '0' else [f'forget {t} ended {rc or \"-\"}']",
     "    bad = [] if rc in ('0', '1') else [f'forget {t} ended {rc or \"-\"}']", TR),
    ('forgotten: t only looked for among published', R,
     "    bad += [f'the record keeps {t} among the names {kind}' for kind in ('published', 'abandoned', 'stuck')\n            if t in after[kind]]",
     "    bad += [f'the record keeps {t} among the names {kind}' for kind in ('published',)\n            if t in after[kind]]", TR),
    ('forgotten: t not looked for', R,
     "    bad += [f'the record keeps {t} among the names {kind}' for kind in ('published', 'abandoned', 'stuck')\n            if t in after[kind]]",
     "", TR),
    ('forgotten: lost only among published', R,
     "    for kind in ('published', 'abandoned', 'stuck'):\n        lost = sorted(set(before[kind]) - set(after[kind]) - {t})",
     "    for kind in ('published',):\n        lost = sorted(set(before[kind]) - set(after[kind]) - {t})", TR),
    ('forgotten: lost unchecked', R, "        if lost:\n            bad.append(f\"the record lost", "        if False:\n            bad.append(f\"the record lost", TR),
    # judge_o's premises
    ('O premise: one name enough', R, "[] if len(first) >= 2 else", "[] if len(first) >= 1 else", TR),
    ('O premise: FROM unchecked', R, "    bad = [] if moved == (t1, pr[t1], pr[t2]) else \\",
     "    bad = [] if (moved[0], moved[2]) == (t1, pr[t2]) else \\", TR),
    ('O premise: TO unchecked', R, "    bad = [] if moved == (t1, pr[t1], pr[t2]) else \\",
     "    bad = [] if moved[:2] == (t1, pr[t1]) else \\", TR),
    ('O premise: node B read unchecked', R, "    if row_moved['ref'] is None or row_moved['ref'][0] != pr[t2]:",
     "    if False:", TR),
    ('O premise: node B read absent only', R, "    if row_moved['ref'] is None or row_moved['ref'][0] != pr[t2]:",
     "    if row_moved['ref'] is None:", TR),
    ('O: common pins not judged', R, "    judge_common('O', k, j, others=(t1,))\n", "", TR),
    # pin_O_refused_other
    ('O refused: two lines allowed', R, "    bad = judge_retire_log(mine, [(t1, 'refused other')], pr)\n",
     "    bad = judge_retire_log(mine[:1], [(t1, 'refused other')], pr)\n", TR),
    ('O refused: found unchecked', R, "            for _, a, fields in mine if a == 'refused other' and fields.get('found') != pr[t2]]",
     "            for _, a, fields in mine if False]", TR),
    # pin_O_stopped
    ('O stopped: once or more', R, "        if len(said[lb]) != 1 or not said[lb][0]['why'].startswith(start):",
     "        if len(said[lb]) < 1 or not said[lb][0]['why'].startswith(start):", TR),
    ('O stopped: held text any refusal', R, "                      ('held', f'retire refused other: snap/{t1} names another commit')):",
     "                      ('held', 'retire refused other: ')):", TR),
    ('O stopped: run2 text unchecked', R, "    for lb, start in (('run2', 'retire refused other: '),",
     "    for lb, start in (('run2', ''),", TR),
    ('O stopped: held not judged', R, "    for lb, start in (('run2', 'retire refused other: '),\n                      ('held', f'retire refused other: snap/{t1} names another commit')):",
     "    for lb, start in (('run2', 'retire refused other: '),):", TR),
    ('O stopped: retired not looked for', R, "if ln['name'] == t1 and ln['kind'] in ('retired', 'forgotten', 'abandoned', 'unsettled')]",
     "if ln['name'] == t1 and ln['kind'] in ('forgotten', 'abandoned', 'unsettled')]", TR),
    ('O stopped: abandoned/unsettled not looked for', R, "if ln['name'] == t1 and ln['kind'] in ('retired', 'forgotten', 'abandoned', 'unsettled')]",
     "if ln['name'] == t1 and ln['kind'] in ('retired', 'forgotten')]", TR),
    ('O stopped: run after unchecked', R, "    bad += [f\"run said: stopped {t1}\" for _ in said['run']]\n", "", TR),
    # pin_O_kept_while_stopped
    ('O kept: commit unchecked', R, "        if p.get('commit') != pr[t1] or p.get('retire') != 'other':",
     "        if p.get('retire') != 'other':", TR),
    ('O kept: retire unchecked', R, "        if p.get('commit') != pr[t1] or p.get('retire') != 'other':",
     "        if p.get('commit') != pr[t1]:", TR),
    ('O kept: count unchecked', R, "        if not p.get('members', '').isdigit() or len(at(snaps, t1)) != int(p['members']) \\\n                or f'{POOL}@{t1}' not in snaps:",
     "        if f'{POOL}@{t1}' not in snaps:", TR),
    ('O kept: pool@t1 unchecked', R, "        if not p.get('members', '').isdigit() or len(at(snaps, t1)) != int(p['members']) \\\n                or f'{POOL}@{t1}' not in snaps:",
     "        if not p.get('members', '').isdigit() or len(at(snaps, t1)) != int(p['members']):", TR),
    ('O kept: dump status unread', R, "    bad = [] if rc == '0' else [f'skyzfs-agent record ended {rc or \"-\"} after the held run']",
     "    bad = []", TR),
    # pin_O_forget_held
    ('O held: rc 1 too', R, "[] if rc == '8' and not out else", "[] if rc in ('8', '1') and not out else", TR),
    ('O held: output unchecked', R, "[] if rc == '8' and not out else", "[] if rc == '8' else", TR),
    # premise_O_kept / pin_O_forget_refused
    ('O refused: absent not judged', R, "    for lb, t in (('forget-absent', 'skz-no-such-name'), ('forget-kept', kept)):",
     "    for lb, t in (('forget-kept', kept),):", TR),
    ('O refused: kept not judged', R, "    for lb, t in (('forget-absent', 'skz-no-such-name'), ('forget-kept', kept)):",
     "    for lb, t in (('forget-absent', 'skz-no-such-name'),):", TR),
    ('O refused: output unchecked', R, "        if rc != '1' or out:\n", "        if rc != '1':\n", TR),
    ('O refused: any non-zero', R, "        if rc != '1' or out:\n", "        if rc == '0' or out:\n", TR),
    ('O refused: kept after unchecked', R, "    if (fd['published'].get(kept) or {}).get('retire') != '-':", "    if False:", TR),
    ('O refused: premise always', R, "[] if kept and kept != '-' else ['no name kept before the forget']", "[]", TR),
    # pin_O_forgotten / control
    ('O forgotten: after dump status unread', R, "    j.holds('pin_O_forgotten', forgot + ([] if rc_ok else ['skyzfs-agent record ended after the forget']), 'server',",
     "    j.holds('pin_O_forgotten', forgot, 'server',", TR),
    ('O forgotten: commit found instead', R, "    forgot = judge_forgotten(t1, pr[t1], c.text('forget.rc')", "    forgot = judge_forgotten(t1, pr[t2], c.text('forget.rc')", TR),
    ('O control: on the record after', R, "judge_forgotten(t1, pr[t1], '0', c.text('forget.out'), sd, sd)", "judge_forgotten(t1, pr[t1], '0', c.text('forget.out'), sd, fd)", TR),
    # pin_O_ref_untouched
    ('O ref: row unchecked', R, "    if row is not None and (row['ref'] != row_moved['ref'] or row['row'] != row_moved['row']):",
     "    if row is not None and row['ref'] != row_moved['ref']:", TR),
    ('O ref: ref unchecked', R, "    if row is not None and (row['ref'] != row_moved['ref'] or row['row'] != row_moved['row']):",
     "    if row is not None and row['row'] != row_moved['row']:", TR),
    ('O ref: absent row ok', R, "    bad = ['no row of it from node B after the case'] if row is None else []", "    bad = []", TR),
    # pin_O_run_after
    ('O run after: one round enough', R, "    bad = [] if len(rounds) >= 2 else [f'{len(rounds)} rounds, not 2 or more']",
     "    bad = [] if len(rounds) >= 1 else [f'{len(rounds)} rounds, not 2 or more']", TR),
    ('O run after: failed rounds ok', R, "    bad += [f\"round {r['n']} failed\" for r in rounds if not r['ok']]\n", "", TR),
    ('O run after: stdout unchecked', R, "    bad += [f\"it said: {ln['kind']} {t1}\" for ln in run if ln['name'] == t1]\n", "", TR),
    ('O run after: stderr unchecked', R, "            if t1 in re.split(r'[\\s:()]+', ln)]", "            if False]", TR),
    ('O run after: stderr substring', R, "            if t1 in re.split(r'[\\s:()]+', ln)]", "            if t1 in ln]", TR),
    ('O run after: record unchecked', R, "            for kind in ('published', 'abandoned', 'stuck') if t1 in k['dump'][kind]]", "            for kind in () if t1 in k['dump'][kind]]", TR),
    ('O: runs held not read', R, "    runs = [lb for lb in ('publish', 'run2', 'held', 'young', 'run') if c.exists(f'{lb}.out')]",
     "    runs = [lb for lb in ('publish', 'run2', 'young', 'run') if c.exists(f'{lb}.out')]", TR),
    ('O: not judged', R, "          'O': judge_o}", "          'O': lambda c, k, j: None}", TR),
    ('read_moved: four fields', R, "    if len(f) != 5 or f[:2] != ['snap', 'moved']:", "    if len(f) < 4 or f[:2] != ['snap', 'moved']:", TR),
    ('read_moved: any verb', R, "    if len(f) != 5 or f[:2] != ['snap', 'moved']:", "    if len(f) != 5 or f[0] != 'snap':", TR),
    # Z: TG1, TG2
    ('Z lower: off by one', R, "if len(down) < oks else []", "if len(down) < oks - 1 else []", TR),
    ('Z lower: none', R, "if len(down) < oks else []", "if False else []", TR),
    ('Z lower: failed rounds counted', R, "    oks = sum(1 for ln in named(run2, 'round')[:before] if ln['ok'])", "    oks = sum(1 for ln in named(run2, 'round')[:before])", TR),
    ('Z lower: every round counted', R, "    oks = sum(1 for ln in named(run2, 'round')[:before] if ln['ok'])", "    oks = sum(1 for ln in named(run2, 'round') if ln['ok'])", TR),
    ('Z lower: round at the term counted', R, "    return sum(1 for a in at if a < t)", "    return sum(1 for a in at if a <= t + 0.25)", TR),
    ('Z lower: rounds.tsv numbering unchecked', R, "            if len(f) != 2 or int(f[0]) != n:", "            if len(f) != 2:", TR),
    ('Z upper: rounds before term', R, "if len(down) > rounds2 else []", "if len(down) > oks else []", TR),
    ('Z TG2: no-answer not ending', R, "ENDING = REFUSING + ('refused no-answer',)", "ENDING = REFUSING", TR),
    ('Z TG2: check removed', R, "    if not pbad and other:\n", "    if False:\n", TR),
    ('Z TG2: retired/gone into the premise', R, "if a not in ENDING + ('retired', 'gone')})", "if a not in ENDING})", TR),
    # The recorder
    ('rec O: not run', REC, "    rcase O forget\n", "", TREC),
    ('rec O: move to head', REC, "nodeb move-snap --snapshot \"$t1\" --to \"snap/$t2\"", "nodeb move-snap --snapshot \"$t1\" --to head", TREC),
    ('rec O: move failure ignored', REC, "        || rig_error \"node B move-snap $t1 to snap/$t2 failed", "        || case_error \"node B move-snap $t1 to snap/$t2 failed", TREC),
    ('rec O: forget after held ended', REC, "    if await_rounds held 1 120; then\n        aforget forget-held \"$t1\"\n    else\n        verdict rounds \"the held run printed no round line in 120 s: $(tail -n 2 \"$CDIR/held.err\")\"\n    fi\n    run_rounds_then_term held 2\n",
     "    run_rounds_then_term held 2\n    aforget forget-held \"$t1\"\n", TREC),
    ('rec O: no held verdict', REC, "        verdict rounds \"the held run printed no round line in 120 s", "        : \"the held run printed no round line in 120 s", TREC),
    ('rec O: kept the first', REC, "$1 == \"published\" && $NF == \"retire=-\" { t = $2 } END", "$1 == \"published\" && $NF == \"retire=-\" && !t { t = $2 } END", TREC),
    ('rec O: kept any', REC, "$1 == \"published\" && $NF == \"retire=-\" { t = $2 } END", "$1 == \"published\" { t = $2 } END", TREC),
    ('rec O: forget-kept always', REC, "    [ -z \"$kept\" ] || aforget forget-kept \"$kept\"\n", "    aforget forget-kept \"$kept\"\n", TREC),
    ('rec O: no person destroy', REC, "    zfs destroy -r \"$POOL@$t1\" 2> \"$CDIR/destroyed.err\" \\\n        || rig_error", "    true 2> \"$CDIR/destroyed.err\" \\\n        || rig_error", TREC),
    ('rec O: destroy without -r', REC, "    zfs destroy -r \"$POOL@$t1\" 2>", "    zfs destroy \"$POOL@$t1\" 2>", TREC),
    ('rec O: forget before destroy', REC, "    zfs destroy -r \"$POOL@$t1\" 2> \"$CDIR/destroyed.err\" \\\n        || rig_error \"the person's zfs destroy -r $POOL@$t1 failed: $(tail -n 2 \"$CDIR/destroyed.err\")\"\n    aforget forget \"$t1\"\n",
     "    aforget forget \"$t1\"\n    zfs destroy -r \"$POOL@$t1\" 2> \"$CDIR/destroyed.err\" \\\n        || rig_error \"the person's zfs destroy -r $POOL@$t1 failed: $(tail -n 2 \"$CDIR/destroyed.err\")\"\n", TREC),
    ('rec O: no forgotten dump', REC, "    aforget forget \"$t1\"\n    adump forgotten-dump\n", "    aforget forget \"$t1\"\n", TREC),
    ('rec O: run2 two rounds', REC, "    abg run2 run --every-s \"$RUN_EVERY\" --keep 1\n    run_rounds_then_term run2 3\n    abg held",
     "    abg run2 run --every-s \"$RUN_EVERY\" --keep 1\n    run_rounds_then_term run2 2\n    abg held", TREC),
    ('rec O: last run keep 60', REC, "    aforget forget \"$t1\"\n    adump forgotten-dump\n    abg run run --every-s \"$RUN_EVERY\" --keep 1\n",
     "    aforget forget \"$t1\"\n    adump forgotten-dump\n    abg run run --every-s \"$RUN_EVERY\" --keep 60\n", TREC),
    ('rec aforget: no timeout', REC, "    timeout 60 \"$AGENT\" forget --name \"$2\" --dir \"$ADIR\"", "    \"$AGENT\" forget --name \"$2\" --dir \"$ADIR\"", TREC),
    ('rec aforget: rc lost', REC, "    timeout 60 \"$AGENT\" forget --name \"$2\" --dir \"$ADIR\" > \"$CDIR/$1.out\" 2> \"$CDIR/$1.err\" || rc=$?",
     "    timeout 60 \"$AGENT\" forget --name \"$2\" --dir \"$ADIR\" > \"$CDIR/$1.out\" 2> \"$CDIR/$1.err\" || true", TREC),
    ('rec rt_nth: always the first', REC, "'$1 ~ /^snap\\// && ++k == n {", "'$1 ~ /^snap\\// && ++k >= 1 {", TREC),
    ('rec rtt: no SIGTERM', REC, "    fi\n    kill -TERM \"$AGENT_PID\" 2>/dev/null || true\n    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.term-at\"\n    await_agent \"$1\" 60\n",
     "    fi\n    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.term-at\"\n    await_agent \"$1\" 60\n", TREC),
    ('rec rtt: no verdict', REC, "        verdict rounds \"the run printed $(rt_rounds \"$1\") round lines, not $2: $(tail -n 2 \"$CDIR/$1.err\")\"\n    fi\n    kill -TERM",
     "        :\n    fi\n    kill -TERM", TREC),
    ('rec rtt: no end awaited', REC, "    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.term-at\"\n    await_agent \"$1\" 60\n    await_rounds \"$1\" 1000000 0 || true\n    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.ended-at\"\n}\n# run:",
     "    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.term-at\"\n    await_rounds \"$1\" 1000000 0 || true\n    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.ended-at\"\n}\n# run:", TREC),
    ('rec rtt: unbounded rounds', REC, "    if ! await_rounds \"$1\" \"$2\" $((120 * $2)); then", "    if ! await_rounds \"$1\" \"$2\" 1000000000; then", TREC),
    ('rec rtt: term-at before the kill', REC, "    kill -TERM \"$AGENT_PID\" 2>/dev/null || true\n    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.term-at\"\n    await_agent \"$1\" 60\n    await_rounds \"$1\" 1000000 0 || true\n    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.ended-at\"\n}\n# run:",
     "    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.term-at\"\n    sleep 2\n    kill -TERM \"$AGENT_PID\" 2>/dev/null || true\n    await_agent \"$1\" 60\n    await_rounds \"$1\" 1000000 0 || true\n    echo \"$EPOCHREALTIME\" > \"$CDIR/$1.ended-at\"\n}\n# run:", TREC),
]
only = os.environ.get('ONLY')
for name, f, old, new, test in M:
    if only and only not in name:
        continue
    if os.environ.get('KIND') and not test.endswith(os.environ['KIND']):
        continue
    d = tempfile.mkdtemp(prefix='p188', dir=TMP)
    shutil.copytree(os.path.join(SRC, 'kernel'), os.path.join(d, 'tests', 'kernel'))
    shutil.copytree(os.path.join(SRC, 'lib'), os.path.join(d, 'tests', 'lib'))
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
