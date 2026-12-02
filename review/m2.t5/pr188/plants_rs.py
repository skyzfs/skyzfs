"""Plants in move-snap (bins/skyzfs-nodeb/src/main.rs), one at a time in
the worktree, restored with git checkout after each; the crate's tests run.
Usage: python3 -I plants_rs.py WORKTREE TARGET_DIR"""
import os
import subprocess
import sys

WT, TGT = sys.argv[1], sys.argv[2]
F = 'bins/skyzfs-nodeb/src/main.rs'
M = [
    ('BASE', None, None),
    ('no guard: expected None', "        expected: Some(now),\n        new_commit: Some(target.commit),",
     "        expected: None,\n        new_commit: Some(target.commit),"),
    ('guard on the value now, read again', "    let ops = vec![RefOp::CasRef {\n        name,\n        expected: Some(now),",
     "    let now = get(name.clone()).await?.unwrap_or(now);\n    let ops = vec![RefOp::CasRef {\n        name,\n        expected: Some(now),"),
    ('lost race retried', "        TxnOutcome::Conflict { .. } => Ok(SnapMove::Raced),",
     "        TxnOutcome::Conflict { actual, .. } => {\n            let ops = vec![RefOp::CasRef { name: format!(\"snap/{snapshot}\"), expected: actual, new_commit: Some(target.commit) }];\n            refs.transact(vol, ops).await.map_err(|e| format!(\"move {snapshot}: {e}\"))?;\n            Ok(SnapMove::Moved(now.commit, target.commit))\n        }"),
    ('lost race said moved', "        TxnOutcome::Conflict { .. } => Ok(SnapMove::Raced),", "        TxnOutcome::Conflict { .. } => Ok(SnapMove::Moved(now.commit, target.commit)),"),
    ('no same-commit refusal', "    if target.commit == now.commit {\n        return Err(format!(\"{to} names the commit {name} names already\"));\n    }\n", ""),
    ('row deleted too', "    let ops = vec![RefOp::CasRef {\n        name,\n        expected: Some(now),\n        new_commit: Some(target.commit),\n    }];",
     "    let ops = vec![RefOp::CasRef {\n        name,\n        expected: Some(now),\n        new_commit: Some(target.commit),\n    }, RefOp::MetaDelete { key: format!(\"skyzfs/snap/{snapshot}\") }];"),
    ('absent target named as snap/T', "        return Ok(SnapMove::Absent(to.to_string()));", "        return Ok(SnapMove::Absent(name));"),
    ('absent target moves to zero', "    let Some(target) = get(to.to_string()).await? else {\n        return Ok(SnapMove::Absent(to.to_string()));\n    };",
     "    let target = get(to.to_string()).await?.unwrap_or(skynbd_refs::RefValue { commit: [0; 32], generation: 0 });"),
    ('moves another ref', "    let name = format!(\"snap/{snapshot}\");", "    let name = format!(\"snap/{snapshot}x\");"),
    ('raced exit 0', "                println!(\"snap\\traced\");\n                6", "                println!(\"snap\\traced\");\n                0"),
    ('moved line FROM and TO swapped', "println!(\"snap\\tmoved\\t{}\\t{}\\t{}\", a.snapshot, hex(&from), hex(&to));",
     "println!(\"snap\\tmoved\\t{}\\t{}\\t{}\", a.snapshot, hex(&to), hex(&from));"),
]
path = os.path.join(WT, F)
env = dict(os.environ, CARGO_TARGET_DIR=TGT)
for name, old, new in M:
    with open(path) as fh:
        s = fh.read()
    if old is not None:
        if s.count(old) != 1:
            print(f'PLANT-ERROR {name}: count={s.count(old)}', flush=True)
            continue
        with open(path, 'w') as fh:
            fh.write(s.replace(old, new))
    r = subprocess.run(['cargo', 'test', '-q', '-p', 'skyzfs-nodeb'], cwd=WT, env=env, capture_output=True, text=True,
                       timeout=1800)
    subprocess.run(['git', 'checkout', '--', F], cwd=WT, check=True)
    fl = [ln for ln in r.stdout.splitlines() if ln.startswith('test ') and ln.endswith('FAILED')]
    if 'error[' in r.stderr or 'error:' in r.stderr and 'could not compile' in r.stderr:
        print(f'BUILD-FAILS {name}: ' + ' '.join(ln for ln in r.stderr.splitlines() if ln.startswith('error'))[:200], flush=True)
    elif old is None:
        print(f"{'passes' if r.returncode == 0 else 'BASE-FAILS'} BASE", flush=True)
    else:
        print(('caught ' if r.returncode else 'MISSED ') + name + (': ' + ' | '.join(fl[:3])[:200] if fl else ''), flush=True)
