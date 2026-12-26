#!/usr/bin/env python3
"""The rigs' pull request path lists hold what the rigs build (E-T23,
docs/skyzfs-m4-encryption-engine-plan.md §4).

A rig that builds skyzfsd, skyzfs-nodeb or skyzfs-agent must start on a
pull request that changes any workspace crate those programs build with:
until M4.5e a change to crates/skynbd-format alone did not start the
publish rig, whose list named the engine but not the format it reads.
Every workflow whose pull request or push paths name a program or a
crate (bins/ or crates/), and every skyzfs-*-rig.yml, is in one of the
tables below, so that a new one must be put in one or the other. A
pinned rig's roots are the programs its `cargo build -p` lines build, so
that a program added to a rig cannot leave its crates out of the list."""
import glob
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cut_plan  # noqa: E402
import rig_paths  # noqa: E402
from rig_paths import (ROOT, WORKFLOWS, built_packages, cargo_closure, closure, matches,  # noqa: E402
                       workflow_file, workflow_paths, workspace_packages)

AGENT_ROOTS = ('bins/skyzfs-agent', 'bins/skyzfsd', 'bins/skyzfs-nodeb')
DAEMON_ROOTS = ('bins/skyzfsd', 'bins/skyzfs-nodeb')

# Workflow -> the crates whose programs the rig builds and runs. Every
# crate in their closure must start the workflow, and they are the
# packages its cargo commands build (built_roots()).
PINNED = {
    'skyzfs-publish-rig.yml': DAEMON_ROOTS,
    'skyzfs-nodeb-rig.yml': ('bins/skyzfs-nodeb',),
    'skyzfs-agent-rig.yml': AGENT_ROOTS,
    # The clone course serves the clone through skyzfs-reguid-launch.
    'skyzfs-restore-rig.yml': AGENT_ROOTS + ('bins/skyzfs-reguid-launch',),
    # cfull and the rebase courses run the agent (SKYZFS_AGENT).
    'skyzfs-cache-rig.yml': AGENT_ROOTS,
    'skyzfs-reguid-rig.yml': ('bins/skyzfs-reguid-launch',),
    # The efficiency harness serves its pool with skyzfsd and reads each
    # commit back with skyzfs-nodeb; its PUT counts move with the engine
    # and the uploader even on a volume that is not encrypted.
    'skyzfs-eff-rig.yml': DAEMON_ROOTS,
    # The image the smoke installs ships these two programs (Dockerfile).
    'k3s-smoke.yml': ('bins/skynbd-csi-driver', 'bins/skynbdd'),
}

# Workflow -> why its list is not held to a closure here.
NOT_PINNED = {
    'skyzfs-cut-daemon.yml': 'pinned by test_cut_plan.py (UPLOAD_ROOTS, and the upload job of cut_plan.py)',
    'skyzfs-daemon-rig.yml': 'by subject on purpose: the daemon and the block path (CLAUDE.md, "The daemon rig")',
    'skyzfs-replay-rig.yml': 'by subject on purpose: the daemon\'s write path (CLAUDE.md, "The replay rig")',
    'skyzfs-control-rig.yml': 'by subject on purpose: the ublk binding and what drives it (CLAUDE.md, "The control rig")',
    'skyzfs-sweep-rig.yml': 'by subject: docs/skyzfs-sweep-courses-plan.md (Order of work, item 3) set its list to its files, the engine\'s sweep.rs, the uploader and the two programs, and records no reason; the rest of the closure (skynbd-store, skynbd-refs among it) starts the publish and efficiency rigs, pinned on the same two programs',
    'skyzfs-cut-rig.yml': 'builds no crate: it records pools with no daemon (CLAUDE.md, "The cut rig")',
    'images.yml': 'k3s-smoke.yml (pinned) builds the same Dockerfile\'s two images on every crate; this one is the image build\'s own smoke',
    'skyzfs-powercut-rig.yml': 'no pull_request trigger: it runs on a push and by dispatch',
}

# What every pinned rig builds with besides the crates.
ALWAYS = ('Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml')

# Workflow -> the files besides its own text whose cargo commands it runs:
# the smoke builds the Dockerfile through .github/actions/k3s-cluster.
BUILDS_FROM = {'k3s-smoke.yml': ('Dockerfile',)}


def built_roots(workflow, extra=None):
    """The directories of the packages a workflow builds with cargo, from
    its text and BUILDS_FROM's files (or `extra`); a package that is not
    the workspace's is given as '?NAME'."""
    files = [workflow_file(workflow)] + [os.path.join(ROOT, f) for f in (
        BUILDS_FROM.get(os.path.basename(workflow), ()) if extra is None else extra)]
    names = set()
    for f in files:
        with open(f) as fh:
            names |= built_packages(fh.read())
    ws = workspace_packages()
    return {ws.get(n, '?' + n) for n in names}


def roots_drift(workflow, roots, extra=None):
    """(programs the workflow builds that are not among `roots`, roots it
    does not build), each sorted."""
    built = built_roots(workflow, extra)
    return sorted(built - set(roots)), sorted(set(roots) - built)


def without(workflow, gone, directory):
    """A copy of the workflow in `directory` with the list entries
    `gone` taken out -> its path."""
    with open(workflow_file(workflow)) as f:
        lines = f.read().splitlines(keepends=True)
    out = os.path.join(directory, workflow)
    with open(out, 'w') as f:
        f.writelines(ln for ln in lines if ln.strip().lstrip('- ').strip('\'"') not in gone)
    return out


def rig_workflows(directory=WORKFLOWS):
    """The workflows to classify, in `directory`: every *.yml whose
    pull_request or push paths name a crate or a program (an entry that
    starts bins/ or crates/), and every skyzfs-*-rig.yml."""
    out = set()
    for f in glob.glob(os.path.join(directory, '*.yml')):
        name = os.path.basename(f)
        paths = workflow_paths(f, 'pull_request') + workflow_paths(f, 'push')
        if (name.startswith('skyzfs-') and name.endswith('-rig.yml')) or any(
                p.startswith(('crates/', 'bins/')) for p in paths):
            out.add(name)
    return out


def unclassified(directory=WORKFLOWS):
    """The workflows of rig_workflows(directory) in neither table."""
    return rig_workflows(directory) - set(PINNED) - set(NOT_PINNED)


def missing(workflow, roots, paths):
    """What a pull request may change without starting the workflow,
    given its list `paths`: crates of the roots' closure (their
    directories), then the files every build reads, then the workflow."""
    out = [c for c in sorted(closure(roots)) if not (matches(c + '/Cargo.toml', paths)
                                                    and matches(c + '/src/lib.rs', paths))]
    return out + [p for p in ALWAYS + ('.github/workflows/' + workflow,) if not matches(p, paths)]


class RigPaths(unittest.TestCase):
    def test_the_rigs_path_lists_hold_their_closures(self):
        for workflow, roots in sorted(PINNED.items()):
            with self.subTest(workflow):
                self.assertEqual(missing(workflow, roots, workflow_paths(workflow)), [],
                                 f'{workflow}: these do not start the rig on a pull request')

    def test_the_roots_are_what_the_rig_builds(self):
        """A pinned rig's roots are the packages its cargo commands build:
        none left out (the next program added to a rig must be pinned),
        none that it does not build."""
        for workflow, roots in sorted(PINNED.items()):
            with self.subTest(workflow):
                self.assertEqual(roots_drift(workflow, roots), ([], []))

    def test_the_control_the_cache_rig_on_the_daemon_alone(self):
        """The cache rig builds and runs the agent: pinned on the daemon's
        roots alone it drifts by the agent, and a copy of its list
        without the agent's crates misses exactly those."""
        w = 'skyzfs-cache-rig.yml'
        self.assertEqual(roots_drift(w, DAEMON_ROOTS), (['bins/skyzfs-agent'], []))
        gone = ('bins/skyzfs-agent/**', 'crates/skyzfs-agent/**', 'crates/skyzfs-nvlist/**')
        with tempfile.TemporaryDirectory() as d:
            cut = workflow_paths(without(w, gone, d))
        self.assertEqual(missing(w, PINNED[w], cut),
                         ['bins/skyzfs-agent', 'crates/skyzfs-agent', 'crates/skyzfs-nvlist'])

    def test_the_control_the_restore_rig_without_the_launcher(self):
        """The restore rig builds skyzfs-reguid-launch: pinned on the
        agent's roots alone it drifts by the launcher, and a copy of its
        list without the launcher misses exactly that crate."""
        w = 'skyzfs-restore-rig.yml'
        self.assertEqual(roots_drift(w, AGENT_ROOTS), (['bins/skyzfs-reguid-launch'], []))
        with tempfile.TemporaryDirectory() as d:
            cut = workflow_paths(without(w, ('bins/skyzfs-reguid-launch/**',), d))
        self.assertEqual(missing(w, PINNED[w], cut), ['bins/skyzfs-reguid-launch'])

    def test_the_control_the_smoke_without_its_dockerfile(self):
        """The smoke's workflow names no package itself: without the
        Dockerfile its roots are missing, so BUILDS_FROM is what pins
        it."""
        self.assertEqual(roots_drift('k3s-smoke.yml', PINNED['k3s-smoke.yml'], extra=()),
                         ([], ['bins/skynbd-csi-driver', 'bins/skynbdd']))

    def test_the_packages_a_command_builds(self):
        text = '\n'.join((
            '# cargo build -p in-a-comment',
            '          mkdir -p out && cargo build --release --locked -p skyzfsd --features test-hooks',
            '          (cd "$src" && cargo build --locked -p skyzfs-agent-cli --features test-hooks \\',
            '            && cargo build --locked --package=skyzfs-nodeb && cargo test -p skyzfs-reguid-launch)',
            'RUN cargo build --release \\',
            '        -p skynbd-csi-driver -p skynbdd --features skynbdd/s3; \\',
            '    install -D target/release/skynbdd -t /out',
            '          cargo tree -p skynbd-tree; cargo clippy -p skynbd-refs',
        ))
        self.assertEqual(built_packages(text), {'skyzfsd', 'skyzfs-agent-cli', 'skyzfs-nodeb',
                                                'skyzfs-reguid-launch', 'skynbd-csi-driver', 'skynbdd'})
        self.assertEqual(built_roots('k3s-smoke.yml', extra=()), set())

    def test_the_control_a_list_without_the_format(self):
        """The check catches one crate left out: the publish rig's list
        without crates/skynbd-format/** misses exactly that crate."""
        w = 'skyzfs-publish-rig.yml'
        paths = workflow_paths(w)
        self.assertIn('crates/skynbd-format/**', paths)
        cut = [p for p in paths if p != 'crates/skynbd-format/**']
        self.assertEqual(missing(w, PINNED[w], cut), ['crates/skynbd-format'])
        # And the files every build reads, and the workflow itself.
        for gone in ALWAYS + ('.github/workflows/' + w,):
            with self.subTest(gone):
                self.assertEqual(missing(w, PINNED[w], [p for p in paths if p != gone]), [gone])

    def test_every_rig_is_classified(self):
        """A workflow that names a crate or a program is pinned or says
        why not; a new one fails here until it is put in one table or the
        other. Neither table names a workflow that is not one of them."""
        self.assertFalse(set(PINNED) & set(NOT_PINNED))
        self.assertEqual(unclassified(), set())
        self.assertEqual(rig_workflows(), set(PINNED) | set(NOT_PINNED))
        for reason in NOT_PINNED.values():
            self.assertTrue(reason.strip())
            self.assertNotIn('\n', reason)

    def test_the_control_a_workflow_in_neither_table(self):
        """The check catches a workflow in neither table, whether its
        pull_request or only its push paths name a crate or a program,
        and passes over one that names neither."""
        texts = {
            'fake-pr.yml': 'on:\n  pull_request:\n    paths:\n      - "crates/skynbd-format/**"\n',
            'fake-push.yml': 'on:\n  push:\n    branches: [main]\n    paths:\n      - bins/skyzfsd/**\n',
            'fake-docs.yml': 'on:\n  pull_request:\n    paths:\n      - docs/**\n',
            'skyzfs-fake-rig.yml': 'on:\n  workflow_dispatch: {}\n',
        }
        with tempfile.TemporaryDirectory() as d:
            for name, text in texts.items():
                with open(os.path.join(d, name), 'w') as f:
                    f.write(text)
            self.assertEqual(unclassified(d), {'fake-pr.yml', 'fake-push.yml', 'skyzfs-fake-rig.yml'})
            # A workflow of the tables in that directory is classified.
            with open(os.path.join(d, 'k3s-smoke.yml'), 'w') as f:
                f.write(texts['fake-pr.yml'])
            self.assertNotIn('k3s-smoke.yml', unclassified(d))

    def test_the_roots_are_crates(self):
        for workflow, roots in sorted(PINNED.items()):
            for r in roots:
                with self.subTest(workflow=workflow, root=r):
                    self.assertTrue(os.path.exists(os.path.join(ROOT, r, 'Cargo.toml')), r)
        self.assertTrue({'crates/skynbd-format', 'crates/skyzfs-crypt', 'crates/skyzfs-ublk-sys',
                         'crates/skyzfs-upload'} <= closure(DAEMON_ROOTS))
        self.assertIn('crates/skyzfs-nvlist', closure(AGENT_ROOTS))

    def test_the_planned_keys_crate_is_listed(self):
        """M4.5f's crate `skyzfs-keys` (docs/skyzfs-m4-encryption-daemon-plan.md,
        section 4) is in every rig whose closure will hold it, and in the
        daemon and replay rigs' lists, before the crate exists. The control:
        a list without the path does not match a file of the crate."""
        path = 'crates/skyzfs-keys/src/lib.rs'
        listed = [w for w, roots in sorted(PINNED.items()) if roots != ('bins/skyzfs-reguid-launch',)]
        listed += ['skyzfs-daemon-rig.yml', 'skyzfs-replay-rig.yml', 'skyzfs-cut-daemon.yml']
        self.assertEqual(len(set(listed)), len(listed))
        # The uploader's own list (cut_plan.UPLOAD_PATHS) names the crate too.
        self.assertTrue(cut_plan.touches_upload([path]))
        for w in listed:
            with self.subTest(workflow=w):
                paths = workflow_paths(w)
                self.assertTrue(matches(path, paths), w)
                # A workflow that lists the crate by name (all but one that
                # lists every crate) fails without that line.
                if 'crates/skyzfs-keys/**' in paths:
                    without = [p for p in paths if p != 'crates/skyzfs-keys/**']
                    self.assertFalse(matches(path, without), w)

    def test_the_proved_crate_starts_what_the_store_starts(self):
        """Code of skyzfs-local moves to skyzfs-proved (FIP-0001): each
        workflow that a change to the store starts, by subject or by its
        closure, on a pull request or a push, starts on a change to the
        proved code too, and so do the replay rig's daemon jobs, which its
        job `plan` chooses by a pattern of its own. The control: a list
        without the crate's line does not match a file of the crate."""
        for local, proved in (
            ('crates/skyzfs-local/src/inplace/state/tests.rs', 'crates/skyzfs-proved/src/maps.rs'),
            ('crates/skyzfs-local/src/inplace/state.rs', 'crates/skyzfs-proved/src/state.rs'),
            ('crates/skyzfs-local/src/inplace/state.rs', 'crates/skyzfs-proved/src/state/discard.rs'),
            ('crates/skyzfs-local/src/inplace/state.rs', 'crates/skyzfs-proved/src/state/maps.rs'),
            ('crates/skyzfs-local/src/inplace/intent.rs', 'crates/skyzfs-proved/src/intent/format.rs'),
        ):
            self.starts_what_it_starts(local, proved)

    def starts_what_it_starts(self, local, proved):
        """One pair of files of the test above."""
        by_name = set()
        for f in glob.glob(os.path.join(WORKFLOWS, '*.yml')):
            w = os.path.basename(f)
            for event in ('pull_request', 'push'):
                paths = workflow_paths(w, event)
                if not matches(local, paths):
                    continue
                with self.subTest(workflow=w, event=event):
                    self.assertTrue(matches(proved, paths), w)
                    if 'crates/skyzfs-proved/**' in paths:
                        by_name.add(w)
                        self.assertFalse(matches(proved, [p for p in paths if p != 'crates/skyzfs-proved/**']), w)
        self.assertTrue({'skyzfs-daemon-rig.yml', 'skyzfs-replay-rig.yml', 'skyzfs-control-rig.yml',
                         'skyzfs-cut-daemon.yml'} <= by_name)
        self.assertTrue(cut_plan.touches_upload([proved]))
        with open(workflow_file('skyzfs-replay-rig.yml')) as fh:
            chosen = re.findall(r"^ *daemon='(.*)'$", fh.read(), re.M)
        self.assertEqual(len(chosen), 1)
        self.assertRegex(local, chosen[0])
        self.assertRegex(proved, chosen[0])

    def test_the_list_is_read_as_github_reads_it(self):
        """workflow_paths() reads the text; where PyYAML is at hand, it
        agrees with a YAML parser on every workflow's pull_request and
        push lists.

        A tripwire on purpose: workflow_paths() reads block lists only, so
        a workflow whose `paths` is written in flow style (`paths: [a, b]`)
        fails here until workflow_paths() learns that style."""
        try:
            import yaml
        except ImportError:
            self.skipTest('no PyYAML')
        for f in sorted(glob.glob(os.path.join(WORKFLOWS, '*.yml'))):
            with open(f) as fh:
                doc = yaml.safe_load(fh)
            on = doc.get(True, doc.get('on'))
            if not isinstance(on, dict):
                continue
            for event in ('pull_request', 'push'):
                trig = on.get(event)
                want = trig.get('paths', []) if isinstance(trig, dict) else []
                with self.subTest(workflow=os.path.basename(f), event=event):
                    self.assertEqual(workflow_paths(os.path.basename(f), event), want)

    def test_paths_that_only_look_alike(self):
        paths = workflow_paths('skyzfs-publish-rig.yml')
        for path in ('crates/skynbd-formatx/src/lib.rs', 'crates/skyzfs-ublk-sysx/a', 'bins/skyzfsd-extra/a',
                     'crates/Cargo.toml', 'crates/rust-toolchain.toml', '.github/workflows/skyzfs-nodeb-rig.yml'):
            self.assertFalse(matches(path, paths), path)

    def test_the_closure_from_cargo(self):
        """The manifests' closure is cargo's (where cargo is at hand), as
        in test_cut_plan.py: it skips where cargo has not fetched the
        workspace's dependencies, and never rewrites Cargo.lock."""
        cargo = shutil.which('cargo')
        if not cargo:
            self.skipTest('no cargo')
        got = subprocess.run([cargo, 'metadata', '--format-version', '1', '--offline', '--locked'], cwd=ROOT,
                             capture_output=True, text=True)
        if got.returncode != 0:
            self.skipTest('cargo metadata: ' + got.stderr[-200:])
        m = json.loads(got.stdout)
        for roots in sorted(set(PINNED.values())):
            with self.subTest(roots):
                self.assertEqual(cargo_closure(m, roots), closure(roots))

    def test_the_module_is_the_one_test_cut_plan_uses(self):
        """Both tests read the lists and the closure through rig_paths.py."""
        with open(os.path.join(rig_paths.HERE, 'test_cut_plan.py')) as f:
            src = f.read()
        self.assertRegex(src, re.compile(r'^import rig_paths', re.M))
        self.assertNotRegex(src, re.compile(r'^def (closure|workflow_paths)\(', re.M))


if __name__ == '__main__':
    unittest.main()
