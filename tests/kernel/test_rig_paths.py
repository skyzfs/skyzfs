#!/usr/bin/env python3
"""The rigs' pull request path lists hold what the rigs build (E-T23,
docs/skyzfs-m4-encryption-engine-plan.md §4).

A rig that builds skyzfsd, skyzfs-nodeb or skyzfs-agent must start on a
pull request that changes any workspace crate those programs build with:
until M4.5e a change to crates/skynbd-format alone did not start the
publish rig, whose list named the engine but not the format it reads.
Every workflow whose pull request or push paths name a program or a
crate (bins/ or crates/), and every skyzfs-*-rig.yml, is in one of the
tables below, so that a new one must be put in one or the other."""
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
import rig_paths  # noqa: E402
from rig_paths import ROOT, WORKFLOWS, cargo_closure, closure, matches, workflow_paths  # noqa: E402

AGENT_ROOTS = ('bins/skyzfs-agent', 'bins/skyzfsd', 'bins/skyzfs-nodeb')
DAEMON_ROOTS = ('bins/skyzfsd', 'bins/skyzfs-nodeb')

# Workflow -> the crates whose programs the rig builds and runs. Every
# crate in their closure must start the workflow.
PINNED = {
    'skyzfs-publish-rig.yml': DAEMON_ROOTS,
    'skyzfs-nodeb-rig.yml': ('bins/skyzfs-nodeb',),
    'skyzfs-agent-rig.yml': AGENT_ROOTS,
    'skyzfs-restore-rig.yml': AGENT_ROOTS,
    'skyzfs-cache-rig.yml': DAEMON_ROOTS,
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
    'skyzfs-sweep-rig.yml': 'by subject on purpose: of the engine it names sweep.rs alone',
    'skyzfs-cut-rig.yml': 'builds no crate: it records pools with no daemon (CLAUDE.md, "The cut rig")',
    'images.yml': 'k3s-smoke.yml (pinned) builds the same Dockerfile\'s two images on every crate; this one is the image build\'s own smoke',
    'skyzfs-powercut-rig.yml': 'no pull_request trigger: it runs on a push and by dispatch',
}

# What every pinned rig builds with besides the crates.
ALWAYS = ('Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml')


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

    def test_the_list_is_read_as_github_reads_it(self):
        """workflow_paths() reads the text; where PyYAML is at hand, it
        agrees with a YAML parser on every workflow's pull_request and
        push lists."""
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
