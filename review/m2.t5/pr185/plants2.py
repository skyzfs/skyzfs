"""#183's plants whose text the head changed (PLANT-ERROR in
plants183-at-head.out), adapted, one at a time, each in a copy of
tests/kernel (and tests/lib, and the agent's source that
test_agent_check.py reads); the test aimed at it is run.
Usage: python3 -I plants2.py TESTS_DIR [TMP]; env ONLY filters by name."""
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
    # #183's plants whose text the head changed, adapted
    ('183 rec S: no wait for retired (adapted)', REC, "    if astamp publish 120 '^retired '; then", "    if false; then", TREC),
    ('183 rec S: wait bound 12 (adapted)', REC, "    if astamp publish 120 '^retired '; then", "    if astamp publish 12 '^retired '; then", TREC),
    ('183 young: record unread (adapted)', R, "    elif t not in yd['abandoned']:\n        bad.append", "    elif False:\n        bad.append", TR),
    ('183 rec A: young with 5 s (adapted)', REC, " --abandoned-keep-s 3600\n", " --abandoned-keep-s 5\n", TREC),
    ('183 S premise: due one round early (adapted)', R, "released.isdigit() and when[after] + 1 > int(released):",
     "released.isdigit() and when[after] > int(released):", TR),
    ('183 S premise: due one round late (adapted)', R, "released.isdigit() and when[after] + 1 > int(released):",
     "released.isdigit() and when[after] + 2 > int(released):", TR),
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
