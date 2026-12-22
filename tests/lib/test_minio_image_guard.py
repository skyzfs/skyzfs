#!/usr/bin/env python3
"""The guard that MinIO is run only as skyzfs-minio:pinned and that no
tracked file but the pin and the files it lists names an upstream MinIO
image (minio_image_guard.py): planted names and runs in made-up files
are caught, the exclusions are the listed ones, and the tree as it is
must be clean. The names are spelt in parts, as in the guard."""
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
BITNAMI = 'bitnami' + '/' + 'minio'
PINNED = 'skyzfs-minio:pinned'
GUARD = os.path.join(HERE, 'minio_image_guard.py')


def run(args, cwd=None, env=None):
    return subprocess.run([sys.executable, GUARD, *args], cwd=cwd, capture_output=True, text=True, env=env)


def lines(text):
    """The line numbers of the findings in TEXT."""
    return sorted({n for n, _ in g.check_bytes(text.encode())})


class Names(unittest.TestCase):
    def test_a_run_by_tag_is_caught(self):
        data = f'step\n  docker run -d --name minio {FORK}:RELEASE.2026-08-04T00-00-00Z server /data\n'
        self.assertEqual(lines(data), [2])

    def test_the_original_is_caught(self):
        self.assertEqual(lines(f'IMAGE=docker.io/{ORIGINAL}:latest\n'), [1])

    def test_the_bitnami_image_is_caught(self):
        self.assertEqual(lines(f'IMAGE={BITNAMI}:2025\n'), [1])

    def test_a_comment_is_caught(self):
        self.assertEqual(lines(f'# {FORK} is the community fork\n'), [1])

    def test_the_pinned_name_and_the_copy_are_not_names_upstream(self):
        data = ('docker run -d skyzfs-minio:pinned server /data\n'
                'MINIO_IMAGE_COPY=ghcr.io/skyzfs/minio\n'
                'curl -sf http://127.0.0.1:9000/minio/health/live\n'
                'mkdir -p "$RUNNER_TEMP/minio-data"\n')
        self.assertEqual(lines(data), [])

    def test_the_pin_file_names_the_fork(self):
        """The exception is load-bearing: the pin file holds the name the
        guard looks for, so without the exception the tree is not clean."""
        with open(os.path.join(ROOT, g.PIN_FILE), 'rb') as fh:
            self.assertNotEqual(g.check_bytes(fh.read()), [])


class Runs(unittest.TestCase):
    """Every `docker run` of MinIO runs skyzfs-minio:pinned."""

    def test_the_pinned_tag_passes(self):
        data = ('docker run -d --name minio -p 9000:9000 \\\n'
                '  -e MINIO_ROOT_USER=minioadmin -e MINIO_ROOT_PASSWORD=minioadmin \\\n'
                f'  {PINNED} server /data\n')
        self.assertEqual(lines(data), [])

    def test_another_tag_of_the_local_name_is_caught(self):
        self.assertEqual(lines('docker run -d --name minio skyzfs-minio:latest server /data\n'), [1])

    def test_the_copy_run_directly_is_caught(self):
        """The copy is pulled by minio-image.sh, which also falls back to
        Docker Hub; a run of the copy by name skips both."""
        self.assertEqual(lines('docker run -d ghcr.io/skyzfs/minio@sha256:00 server /data\n'), [1])

    def test_another_spelling_is_caught(self):
        self.assertEqual(lines('docker run -d quay.io/MinIO/server:x server /data\n'), [1])

    def test_a_run_line_after_line_is_read_whole(self):
        data = ('x=1\n'
                'docker run -d --name store \\\n'
                '  -v "$d:/data" \\\n'
                '  -e A=b \\\n'
                f'  quay.io/someone/minio:x server /data\n')
        self.assertEqual(lines(data), [2])

    def test_the_forms_of_options(self):
        for opts in ('-dit', '-d -p9000:9000', '-e=A=b', '--rm --network host', '--network=host -dp 9000:9000',
                     '-v "$d:/data" --name minio', '--', '--env A=b --restart always'):
            with self.subTest(opts=opts):
                self.assertEqual(lines(f'docker run {opts} {PINNED} server /data\n'), [])
                self.assertEqual(lines(f'docker run {opts} skyzfs-minio:old server /data\n'), [1])

    def test_docker_container_run_and_create(self):
        for cmd in ('docker container run', 'docker create', 'docker container create', 'sudo docker run'):
            with self.subTest(cmd=cmd):
                self.assertEqual(lines(f'{cmd} -d --name minio minio-local:1 server /data\n'), [1])
                self.assertEqual(lines(f'{cmd} -d --name minio {PINNED} server /data\n'), [])

    def test_a_flag_the_guard_does_not_know_fails_closed(self):
        """An unknown long flag is taken to have a value, so it eats the
        image and the run is a finding, not a pass."""
        self.assertEqual(lines(f'docker run -d --name minio --some-new-flag {PINNED} server /data\n'), [1])

    def test_a_variable_set_to_the_pin_passes(self):
        data = (f'IMAGE={PINNED}\n'
                'up() {\n'
                '    docker run -d --name minio -p 9000:9000 -v "$dir:/data" \\\n'
                '        "$IMAGE" server /data > /dev/null\n'
                '}\n')
        self.assertEqual(lines(data), [])
        self.assertEqual(lines(data.replace('"$IMAGE"', '"${IMAGE}"')), [])
        self.assertEqual(lines(data.replace(f'IMAGE={PINNED}', f'readonly IMAGE="{PINNED}"')), [])

    def test_a_variable_in_a_workflow_s_env_set_to_the_pin_passes(self):
        data = (f'    env:\n      IMAGE: {PINNED}\n'
                '    steps:\n      - run: docker run -d --name minio "$IMAGE" server /data\n')
        self.assertEqual(lines(data), [])

    def test_a_variable_that_is_not_the_pin_is_caught(self):
        for setting in ('IMAGE=$1', 'IMAGE=${MINIO_IMAGE:-skyzfs-minio:pinned}', 'IMAGE=$(pick)',
                        '', 'IMAGE=skyzfs-minio:pinned\nIMAGE=$OTHER'):
            with self.subTest(setting=setting):
                data = f'{setting}\ndocker run -d --name minio "$IMAGE" server /data\n'
                self.assertEqual(lines(data), [data.count('\n')])

    def test_a_variable_set_to_a_minio_image_is_caught_without_a_minio_word_in_the_run(self):
        data = 'IMG=quay.io/someone/minio:x\ndocker run -d "$IMG" server /data\n'
        self.assertEqual(lines(data), [2])

    def test_an_image_built_from_variables_is_caught(self):
        for image in ('"$REG/skyzfs-minio:pinned"', '"${IMG:-skyzfs-minio:pinned}"', '"${{ env.IMG }}"',
                      '"$(cat image)"', '"skyzfs-minio:$TAG"'):
            with self.subTest(image=image):
                self.assertEqual(lines(f'docker run -d --name minio {image} server /data\n'), [1])

    def test_a_run_of_another_image_passes(self):
        """Limits: a run whose words do not name MinIO and whose image
        is not set to a MinIO name in the same file is not MinIO's."""
        data = ('docker run --rm alpine true\n'
                'docker run --rm "$BUSYBOX" sh -c true\n'
                'docker run --rm -v "$PWD:/src" rust:1 cargo build\n')
        self.assertEqual(lines(data), [])

    def test_comment_and_prose_lines_are_not_runs(self):
        data = ('# every `docker run` of MinIO uses the local tag\n'
                '// docker run minio somewhere\n')
        self.assertEqual(lines(data), [])

    def test_a_service_container_or_a_base_image(self):
        self.assertEqual(lines('    services:\n      minio:\n        image: ghcr.io/skyzfs/minio:x\n'), [3])
        self.assertEqual(lines(f'        image: {PINNED}\n'), [])
        self.assertEqual(lines('FROM quay.io/someone/minio:x AS store\n'), [1])
        self.assertEqual(lines('        image: ubuntu-26.04\nFROM debian:bookworm-slim\n'), [])


class Files(unittest.TestCase):
    def test_a_planted_name_ends_the_guard_with_1(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, 'plant.yml')
            with open(p, 'w') as fh:
                fh.write(f'      - run: |\n          docker run -d {FORK}:RELEASE.2026-08-04T00-00-00Z\n')
            r = run([p])
            self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
            self.assertIn(f'{p}:2: names {FORK}', r.stdout)

    def test_a_planted_run_ends_the_guard_with_1(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, 'plant.sh')
            with open(p, 'w') as fh:
                fh.write('IMG=$1\ndocker run -d --name minio "$IMG" server /data\n')
            r = run([p])
            self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
            self.assertIn(f'{p}:2: a docker run of MinIO runs $IMG', r.stdout)

    def test_a_clean_file_passes(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, 'clean.sh')
            with open(p, 'w') as fh:
                fh.write(f'bash tests/lib/minio-image.sh\ndocker run -d {PINNED} server /data\n')
            r = run([p])
            self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_a_file_that_cannot_be_read_is_the_guard_s_own_error(self):
        r = run([os.path.join(HERE, 'no-such-file')])
        self.assertEqual(r.returncode, 2)

    def test_the_whole_tree_is_read_but_the_listed_exclusions(self):
        """In a made-up repository: a tracked file anywhere that names the
        fork or runs MinIO by another name is caught; the pin file,
        NOTICE, docs/, the guard and its test are not read."""
        with tempfile.TemporaryDirectory() as d:
            files = {
                '.github/workflows/x.yml': f'docker run {FORK}:t\n',
                'scripts/up.sh': f'docker run -d --name minio {BITNAMI} server /data\n',
                'bins/x/Dockerfile': 'FROM quay.io/someone/minio:x\n',
                'crates/a/tests/s3.rs': 'let image = "skyzfs-minio:pinned";\n',
                'Makefile': 'run:\n\tdocker run -d --name minio skyzfs-minio:old server /data\n',
                'tests/lib/minio-image.env': f'MINIO_IMAGE_HUB=docker.io/{FORK}\n',
                'NOTICE': f'docker.io/{FORK}\n',
                'docs/manual.md': f'docker run {ORIGINAL}\n',
                'tests/lib/minio_image_guard.py': f'# {FORK}\n',
                'tests/lib/test_minio_image_guard.py': f'# {FORK}\n',
            }
            for f, text in files.items():
                os.makedirs(os.path.join(d, os.path.dirname(f)), exist_ok=True)
                with open(os.path.join(d, f), 'w') as fh:
                    fh.write(text)
            env = dict(os.environ, GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM='1')
            subprocess.run(['git', 'init', '-q'], cwd=d, check=True, env=env)
            subprocess.run(['git', 'add', '.'], cwd=d, check=True, env=env)
            r = run([], cwd=d, env=env)
            self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
            where = sorted({ln.split(':', 2)[0] + ':' + ln.split(':', 2)[1] for ln in r.stdout.splitlines()})
            self.assertEqual(where, ['.github/workflows/x.yml:1', 'Makefile:2', 'bins/x/Dockerfile:1', 'scripts/up.sh:1'])

    def test_the_exclusions_are_listed(self):
        self.assertEqual(set(g.EXCLUDED_FILES), {
            'tests/lib/minio-image.env', 'NOTICE',
            'tests/lib/minio_image_guard.py', 'tests/lib/test_minio_image_guard.py'})
        self.assertEqual(g.EXCLUDED_DIRS, ('docs/',))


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
        self.assertGreater(len(files), 500)
        for f in ('.github/workflows/ci.yml', 'tests/bench/minio.sh', 'Dockerfile', 'CLAUDE.md',
                  'scripts/ci/docs-only.sh', 'crates/skynbd-store/src/s3.rs'):
            self.assertIn(f, files)
        for f in (g.PIN_FILE, 'NOTICE', 'docs/manual-testing.md', 'tests/lib/minio_image_guard.py'):
            self.assertNotIn(f, files)


if __name__ == '__main__':
    unittest.main()
