import os, subprocess, sys
WT, TGT = sys.argv[1], sys.argv[2]
F = 'bins/skyzfs-nodeb/src/main.rs'
M = [
 ('probe: the fixture has a row', '        let row = refs.meta_get(vol, "skyzfs/snap/t").await.expect("meta_get");\n',
  '        let row = refs.meta_get(vol, "skyzfs/snap/t").await.expect("meta_get");\n        assert!(row.is_some(), "the fixture has no row skyzfs/snap/t");\n'),
 ('moves another ref', '    let name = format!("snap/{snapshot}");\n    let get = |n: String|', '    let name = format!("snap/{snapshot}x");\n    let get = |n: String|'),
 ('moves snap/T to the commit of snap/T read first (no-op write)', '        new_commit: Some(target.commit),\n    }];', '        new_commit: Some(now.commit),\n    }];'),
]
path = os.path.join(WT, F)
env = dict(os.environ, CARGO_TARGET_DIR=TGT)
for name, old, new in M:
    s = open(path).read()
    if s.count(old) != 1:
        print(f'PLANT-ERROR {name}: count={s.count(old)}', flush=True); continue
    open(path, 'w').write(s.replace(old, new))
    r = subprocess.run(['cargo', 'test', '-q', '-p', 'skyzfs-nodeb', 'move_snap'], cwd=WT, env=env, capture_output=True, text=True, timeout=1800)
    subprocess.run(['git', 'checkout', '--', F], cwd=WT, check=True)
    fl = [ln for ln in (r.stdout + r.stderr).splitlines() if 'panicked' in ln or ln.endswith('FAILED')]
    print(('caught ' if r.returncode else 'MISSED ') + name + (': ' + ' | '.join(fl[:3])[:300] if fl else ''), flush=True)
