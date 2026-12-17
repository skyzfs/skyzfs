#!/usr/bin/env python3
"""The rigs' path lists and the crates they must name: shared by
test_cut_plan.py (the cut rig on the daemon) and test_rig_paths.py (the
other rigs that build the daemon, node B or the agent), so that the two
cannot disagree on what a workflow's list holds or what a crate builds
with.

It uses no module outside Python's own library (a workflow's list is
read from its text, not with PyYAML), so that it runs wherever the
tests that import it run."""
import fnmatch
import os
import re
import tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
WORKFLOWS = os.path.join(ROOT, '.github', 'workflows')


def workflow_file(workflow):
    """A workflow's name under .github/workflows, or a path -> the path."""
    return workflow if os.sep in workflow else os.path.join(WORKFLOWS, workflow)


def workflow_paths(workflow, event='pull_request'):
    """The `paths` of the workflow's trigger `event` (a key of `on:`, two
    spaces in) -> the list, in order; [] when the trigger has none."""
    with open(workflow_file(workflow)) as f:
        lines = f.read().splitlines()
    out, inside, in_paths = [], False, False
    for ln in lines:
        if not inside:
            inside = re.fullmatch(rf'  {re.escape(event)}:\s*(#.*)?', ln) is not None
            continue
        if not ln.strip() or ln.lstrip().startswith('#'):
            continue
        indent = len(ln) - len(ln.lstrip())
        if indent <= 2:
            break
        if indent == 4:
            in_paths = ln.strip().startswith('paths:')
            continue
        item = ln.strip()
        if in_paths and item.startswith('- '):
            out.append(item[2:].split(' #', 1)[0].strip().strip('\'"'))
    return out


def matches(path, patterns):
    """Whether a changed file's path is in a list of path filters."""
    return any(path.startswith(p[:-2]) if p.endswith('/**') else fnmatch.fnmatch(path, p) for p in patterns)


def in_workflow(path, workflow):
    """Whether a pull request that changes `path` starts the workflow."""
    return matches(path, workflow_paths(workflow))


def toml(path):
    with open(os.path.join(ROOT, path, 'Cargo.toml'), 'rb') as f:
        return tomllib.load(f)


def closure(roots):
    """The workspace crates the roots build with (their dependencies and
    build dependencies, on every target, not the dev ones), from the
    manifests -> their directories, relative to the repository."""
    ws = {n: d['path'] for n, d in toml('.')['workspace']['dependencies'].items()
          if isinstance(d, dict) and 'path' in d}
    seen, todo = set(), list(roots)
    while todo:
        crate = todo.pop()
        if crate in seen:
            continue
        seen.add(crate)
        m = toml(crate)
        tables = [m.get('dependencies', {}), m.get('build-dependencies', {})]
        for t in m.get('target', {}).values():
            tables += [t.get('dependencies', {}), t.get('build-dependencies', {})]
        for table in tables:
            for name, spec in table.items():
                if not isinstance(spec, dict):
                    continue
                if spec.get('workspace') and name in ws:
                    todo.append(ws[name])
                elif 'path' in spec:
                    todo.append(os.path.normpath(os.path.join(crate, spec['path'])))
    return seen


def workspace_packages():
    """The workspace's package names -> their directories."""
    return {toml(d)['package']['name']: d for d in toml('.')['workspace']['members']}


CARGO_BUILDS = re.compile(r'\bcargo\s+(?:build|run|test|install)\b')
PACKAGE = re.compile(r'(?:^|\s)(?:-p|--package)(?:\s+|=)([A-Za-z0-9_-]+)')


def built_packages(text):
    """The packages named with -p or --package by the `cargo build`,
    `run`, `test` and `install` commands in a workflow's or a
    Dockerfile's text -> a set of names. Comment lines are skipped, a
    line that ends in a backslash goes on in the next, and a line is cut
    into commands at &&, ||, |, ; and parentheses, so that `mkdir -p`
    beside a cargo command is not read as a package."""
    lines = [ln for ln in text.splitlines() if not ln.lstrip().startswith('#')]
    out = set()
    for ln in re.sub(r'\\\n\s*', ' ', '\n'.join(lines)).splitlines():
        for cmd in re.split(r'&&|\|\||[|;()]', ln):
            if CARGO_BUILDS.search(cmd):
                out |= set(PACKAGE.findall(cmd))
    return out


def cargo_closure(metadata, roots):
    """The same closure from `cargo metadata --format-version 1`'s
    output (parsed), for the check of closure() against cargo."""
    pk = {p['id']: os.path.relpath(os.path.dirname(p['manifest_path']), ROOT) for p in metadata['packages']}
    nodes = {n['id']: n for n in metadata['resolve']['nodes']}
    ws = set(metadata['workspace_members'])
    seen, todo = set(), [i for i in ws if pk[i] in roots]
    while todo:
        i = todo.pop()
        if i in seen:
            continue
        seen.add(i)
        todo += [d['pkg'] for d in nodes[i]['deps'] if any(k.get('kind') in (None, 'build') for k in d['dep_kinds'])]
    return {pk[i] for i in seen if i in ws}
