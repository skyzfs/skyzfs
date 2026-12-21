#!/usr/bin/env python3
"""The guard that no file under .github/ or tests/ but the pin names an
upstream MinIO image (minio_image_guard.py): planted names in made-up
files are caught, the pin file is the one exception, and the tree as it
is must be clean. The names are spelt in parts, as in the guard."""
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
import minio_image_guard as g  # noqa: E402

FORK = 'pgsty' + '/' + 'minio'
ORIGINAL = 'minio' + '/' + 'minio'
GUARD = os.path.join(HERE, 'minio_image_guard.py')


def run(args, cwd=None):
    return subprocess.run([sys.executable, GUARD, *args], cwd=cwd, capture_output=True, text=True)


class Text(unittest.TestCase):
    def test_a_run_by_tag_is_caught(self):
        data = f'step\n  docker run -d --name minio {FORK}:RELEASE.2026-08-04T00-00-00Z server /data\n'.encode()
        self.assertEqual(g.check_bytes(data), [(2, FORK)])

    def test_the_original_is_caught(self):
        self.assertEqual(g.check_bytes(f'IMAGE=docker.io/{ORIGINAL}:latest\n'.encode()), [(1, ORIGINAL)])

    def test_a_comment_is_caught(self):
        self.assertEqual(g.check_bytes(f'# {FORK} is the community fork\n'.encode()), [(1, FORK)])

    def test_the_pinned_name_and_the_copy_are_not_names_upstream(self):
        data = (b'docker run -d skyzfs-minio:pinned server /data\n'
                b'ghcr.io/skyzfs/minio@sha256:00\n'
                b'curl -sf http://127.0.0.1:9000/minio/health/live\n'
                b'mkdir -p "$RUNNER_TEMP/minio-data"\n')
        self.assertEqual(g.check_bytes(data), [])

    def test_the_pin_file_names_the_fork(self):
        """The exception is load-bearing: the pin file holds the name the
        guard looks for, so without the exception the tree is not clean."""
        with open(os.path.join(ROOT, g.PIN_FILE), 'rb') as fh:
            self.assertNotEqual(g.check_bytes(fh.read()), [])


class Files(unittest.TestCase):
    def test_a_planted_name_ends_the_guard_with_1(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, 'plant.yml')
            with open(p, 'w') as fh:
                fh.write(f'      - run: |\n          docker run -d {FORK}:RELEASE.2026-08-04T00-00-00Z\n')
            r = run([p])
            self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
            self.assertIn(f'{p}:2: names {FORK}', r.stdout)

    def test_a_clean_file_passes(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, 'clean.sh')
            with open(p, 'w') as fh:
                fh.write('bash tests/lib/minio-image.sh\ndocker run -d skyzfs-minio:pinned server /data\n')
            r = run([p])
            self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_a_file_that_cannot_be_read_is_the_guard_s_own_error(self):
        r = run([os.path.join(HERE, 'no-such-file')])
        self.assertEqual(r.returncode, 2)

    def test_a_planted_name_in_a_tracked_file_is_caught_from_the_root(self):
        """In a made-up repository: a tracked workflow that names the fork
        is caught, the pin file is not, and a file outside .github/ and
        tests/ is not read."""
        with tempfile.TemporaryDirectory() as d:
            os.makedirs(os.path.join(d, '.github', 'workflows'))
            os.makedirs(os.path.join(d, 'tests', 'lib'))
            os.makedirs(os.path.join(d, 'docs'))
            files = {
                '.github/workflows/x.yml': f'docker run {FORK}:t\n',
                'tests/lib/minio-image.env': f'MINIO_IMAGE_HUB=docker.io/{FORK}\n',
                'docs/manual.md': f'docker run {ORIGINAL}\n',
            }
            for f, text in files.items():
                with open(os.path.join(d, f), 'w') as fh:
                    fh.write(text)
            env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM='1')
            subprocess.run(['git', 'init', '-q'], cwd=d, check=True, env=env)
            subprocess.run(['git', 'add', '.'], cwd=d, check=True, env=env)
            r = subprocess.run([sys.executable, GUARD], cwd=d, capture_output=True, text=True, env=env)
            self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
            self.assertEqual(r.stdout.splitlines(), [
                f'.github/workflows/x.yml:1: names {FORK}; take the image through tests/lib/minio-image.sh '
                f'(the pin is in {g.PIN_FILE}) and run skyzfs-minio:pinned'])


class Tree(unittest.TestCase):
    def test_the_tree_is_clean(self):
        r = run([], cwd=ROOT)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_the_tree_is_read(self):
        cwd = os.getcwd()
        try:
            os.chdir(ROOT)
            files = g.default_files()
        finally:
            os.chdir(cwd)
        self.assertGreater(len(files), 100)
        self.assertIn('.github/workflows/ci.yml', files)
        self.assertIn('tests/bench/minio.sh', files)
        self.assertNotIn(g.PIN_FILE, files)


if __name__ == '__main__':
    unittest.main()
