#!/usr/bin/env python3
"""The guard that every rig gives a choice of encryption where step
M4.5f10 refuses a run without one (encryption_choice_guard.py): made-up
scripts, each run planted with and without its choice, and the tree as
it is, which must be clean, with every choice in it load-bearing: taking
any one away is caught."""
import os
import re
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
import encryption_choice_guard as g  # noqa: E402

PLAIN = '"${SKZ_PLAIN_CREATE[@]}"'


def found(path, text):
    return [n for n, _ in g.check_text(path, text)]


class Shell(unittest.TestCase):
    def test_a_create_with_endpoint_and_no_choice_is_caught(self):
        self.assertEqual(found('x.sh', 'timeout 90 "$SKYZFSD" create --dir D --endpoint E --bucket B --volume V\n'), [1])

    def test_each_choice_is_taken(self):
        for c in ('--no-encryption', '--passphrase-file P', '--passphrase-env N', '--passphrase-stdin',
                  '--generate-passphrase-file P', PLAIN):
            with self.subTest(c):
                self.assertEqual(found('x.sh', f'"$SKYZFSD" create --dir D --endpoint E --volume V {c}\n'), [])

    def test_a_node_b_option_is_not_a_create_s_choice(self):
        self.assertEqual(found('x.sh', '"$SKYZFSD" create --dir D --endpoint E --volume V --plain\n'), [1])

    def test_a_create_with_no_endpoint_takes_no_choice(self):
        self.assertEqual(found('x.sh', 'lim 60 "$SKYZFSD" create --dir "$DIR" --size "$BYTES" >&2 || die\n'), [])

    def test_continued_lines_are_one_command(self):
        text = ('x=1\n'
                'if ! lim 180 "$CUT_SKYZFSD" create --dir "$d" \\\n'
                '    --endpoint "$E" --bucket "$B" --volume v \\\n'
                '    > "$d/out" 2>&1; then\n'
                '    rig_error "skyzfsd create failed"\n'
                'fi\n')
        self.assertEqual(found('x.sh', text), [2])
        self.assertEqual(found('x.sh', text.replace('--volume v', '--volume v ' + PLAIN)), [])
        # The choice on a later continued line counts.
        self.assertEqual(found('x.sh', text.replace('> "$d/out"', '--no-encryption > "$d/out"')), [])

    def test_a_create_named_in_a_message_is_not_a_run(self):
        self.assertEqual(found('x.sh', 'rig_error "skyzfsd create --endpoint $E failed"\n'), [])
        self.assertEqual(found('x.sh', 'echo "$SKYZFSD create --endpoint E"\n'), [])

    def test_an_argv_built_in_a_variable_is_followed(self):
        text = ('place=()\n'
                'if [ "$UPLOAD" = 1 ]; then\n'
                '    place=(--endpoint "$E" --bucket "$B" --volume "cut-$NAME")\n'
                'fi\n'
                'timeout 90 "$SKYZFSD" create --dir "$VOL" "${place[@]}" > log 2>&1\n')
        self.assertEqual(found('x.sh', text), [5])
        self.assertEqual(found('x.sh', text.replace('"cut-$NAME")', '"cut-$NAME" ' + PLAIN + ')')), [])
        self.assertEqual(found('x.sh', text.replace('"${place[@]}"', '"${place[@]}" --no-encryption')), [])
        # An array assignment over several lines.
        multi = text.replace('    place=(--endpoint "$E" --bucket "$B" --volume "cut-$NAME")\n',
                             '    place=(\n        --endpoint "$E"\n        --volume v\n    )\n')
        self.assertEqual(found('x.sh', multi), [8])
        self.assertEqual(found('x.sh', multi.replace('--volume v\n', '--volume v --no-encryption\n')), [])

    def test_a_variable_appended_to_is_followed(self):
        text = ('args=()\n'
                'args+=(--endpoint "$E" --volume v)\n'
                'lim 10 "$SKYZFSD" create --dir D "${args[@]}"\n')
        self.assertEqual(found('x.sh', text), [3])
        self.assertEqual(found('x.sh', text + 'args+=(' + PLAIN + ')\n'), [])

    def test_a_commented_create_is_not_read(self):
        self.assertEqual(found('x.sh', '    # "$SKYZFSD" create --endpoint E --volume V\n'), [])

    def test_a_node_b_run_with_no_choice_is_caught(self):
        for line in ('timeout 300 "$SKZ_NODEB" bucket --endpoint E --bucket B --volume V > log',
                     'nodeb() { local c=$1; shift; timeout 300 "$NODEB" "$c" --endpoint E "$@"; }',
                     'h=$("$NODEB" decode-refs --file "$f" 2> /dev/null | awk 1)',
                     '"$NODEB" decode-refs --file "$f" > out || rc=$?',
                     'sudo env A=1 target/debug/skyzfs-nodeb refs --endpoint E --volume V'):
            with self.subTest(line):
                self.assertEqual(found('x.sh', line + '\n'), [1])
                fixed = re.sub(r'(NODEB\}?"? "?[$\w-]+"?|skyzfs-nodeb refs)', r'\1 --plain', line, count=1)
                self.assertNotEqual(fixed, line)
                self.assertEqual(found('x.sh', fixed + '\n'), [])
                self.assertEqual(found('x.sh', line.replace('--endpoint', '--passphrase-file P --endpoint')
                                       .replace('--file', '--passphrase-file P --file') + '\n'), [])

    def test_a_wrapper_right_after_a_bracket_is_still_a_wrapper(self):
        """`timeout N` (or `lim N`, `sudo`, `VAR=x`) right after `$(` or
        `(` with no space: the command after it is in command position."""
        create = 'out=$(timeout 90 "$SKYZFSD" create --dir D --endpoint E --volume V)\n'
        self.assertEqual(found('x.sh', create), [1])
        self.assertEqual(found('x.sh', create.replace('--volume V', '--volume V --no-encryption')), [])
        nodeb = '(timeout 300 "$NODEB" refs --endpoint E --volume V) > out\n'
        self.assertEqual(found('x.sh', nodeb), [1])
        self.assertEqual(found('x.sh', nodeb.replace(' refs', ' refs --plain')), [])
        for line in ('h=$(lim 30 "$NODEB" row --endpoint E)', '{ sudo "$NODEB" row --endpoint E; }',
                     '(A=1 "$SKYZFSD" create --endpoint E)'):
            with self.subTest(line):
                self.assertEqual(found('x.sh', line + '\n'), [1])

    def test_node_b_as_an_argument_or_a_value_is_not_a_run(self):
        for line in ('python3 -I "$HERE/cut_watch.py" "$RDIR" "$NODEB" "$S3_ENDPOINT" "$S3_BUCKET"',
                     'sudo env CUT_NODEB="$PWD/target/debug/skyzfs-nodeb" SKZ_S3_ENDPOINT=x bash rig.sh',
                     '[ -x "$NODEB" ] || exit 64',
                     'NODEB=${CUT_NODEB:-}'):
            with self.subTest(line):
                self.assertEqual(found('x.sh', line + '\n'), [])

    def test_a_workflow_s_run_block_is_read_as_shell(self):
        text = ('jobs:\n  a:\n    steps:\n      - run: |\n'
                '          "$SKYZFSD" create --dir d \\\n'
                '            --endpoint http://127.0.0.1:9000 --bucket b --volume v\n')
        self.assertEqual(found('w.yml', text), [5])
        self.assertEqual(found('w.yml', text.replace('--volume v', '--volume v --no-encryption')), [])

    def runs_of(self, text):
        """The `run:` values of a workflow fixture as YAML reads them; the
        fixture must parse. None where PyYAML is not installed: the guard
        itself does not need it."""
        try:
            import yaml
        except ImportError:
            return None
        steps = yaml.safe_load(text)['jobs']['a']['steps']
        return [step['run'] for step in steps if 'run' in step]

    def test_a_workflow_s_one_line_run_is_read_as_shell(self):
        """`run: CMD` and `- run: CMD` on one line, plain or in YAML's
        single or double quotes: the command after the key is in command
        position, as in a `run: |` block, and keeps its line number. Each
        fixture is valid YAML, and the guard judges it as it judges the
        command YAML reads from it."""
        head = 'jobs:\n  a:\n    steps:\n'
        for step, choice in (
                ('      - run: skyzfs-nodeb bucket --endpoint e --bucket b --volume v', ' --plain'),
                ("      - run: '\"$SKZ_NODEB\" bucket --endpoint e --bucket b --volume v'", ' --plain'),
                ("      - run: 'skyzfs-nodeb refs --endpoint e --volume v'", ' --plain'),
                ("      - run: 'echo \"it''s\"; skyzfs-nodeb refs --endpoint e'", ' --plain'),
                ('      - run: skyzfsd create --dir d --endpoint e --bucket b --volume v', ' --no-encryption'),
                ('      - run: timeout 90 "$SKYZFSD" create --dir d --endpoint e --volume v', ' --no-encryption'),
                ('      - run: "\\"$SKYZFSD\\" create --dir d --endpoint e --volume v"', ' --no-encryption'),
                ('      - run: "skyzfsd create --dir \\"d e\\" --endpoint e"', ' --no-encryption'),
                ("      - name: x\n        run: '\"$AGENT\" restore --endpoint e --source s'", ' --plain')):
            quoted = step[-1] in '\'"'
            given = step[:-1] + choice + step[-1] if quoted else step + choice
            for ext in ('w.yml', 'w.yaml'):
                with self.subTest(step=step, ext=ext):
                    text = head + step + '\n'
                    self.assertEqual(found(ext, text), [text.count('\n')])
                    self.assertEqual(found(ext, head + given + '\n'), [])
                    for t in (text, head + given + '\n'):
                        runs = self.runs_of(t)
                        if runs is not None:
                            self.assertEqual(len(runs), 1)
                            # The command YAML reads is valid shell.
                            sh = subprocess.run(['bash', '-n', '-c', runs[0]], capture_output=True, text=True)
                            self.assertEqual(sh.returncode, 0, runs[0] + ': ' + sh.stderr)
                            self.assertEqual(bool(found('x.sh', runs[0] + '\n')), bool(found(ext, t)), runs[0])
        # A value that names no run, a message in quotes, and the key alone
        # are nothing.
        for step in ('      - run: echo "skyzfsd create --endpoint e"',
                     "      - run: 'echo \"skyzfsd create --endpoint e\"'",
                     '      - run: |\n          echo hi'):
            with self.subTest(step=step):
                self.assertEqual(found('w.yml', head + step + '\n'), [])
                self.runs_of(head + step + '\n')  # parses

    def test_yaml_quotes_are_taken_off_a_one_line_run_only(self):
        self.assertEqual(g.yaml_unquote("'a ''b'' c'"), "a 'b' c")
        self.assertEqual(g.yaml_unquote('"a \\"b\\" \\\\ c"'), 'a "b" \\ c')
        # Shell quotes that begin the command are not YAML's.
        for v in ('"$NODEB" refs --endpoint e', "'a' b", '"a" "b"', 'plain words', "'unclosed"):
            with self.subTest(v=v):
                self.assertEqual(g.yaml_unquote(v), v)


class Agent(unittest.TestCase):
    """skyzfs-agent restore, browse and rebase (M4.5f10 refuses them with
    no choice); its other commands open no key and are not judged."""

    def test_each_command_with_no_choice_is_caught(self):
        for line in ('lim 1800 "$AGENT" restore --endpoint E --bucket B --source S --snapshot t "$@" > out',
                     '    "$AGENT" browse --endpoint E --source S',
                     '"$CUT_AGENT" rebase --volume "$VOL" --run "$RUN" --dir "$d" --skyzfsd "$SKYZFSD" "$@"',
                     'target/release/skyzfs-agent rebase --volume V --discard-local',
                     # Handed to a driver after `--`, its command a variable.
                     'lim 1500 python3 -I d.py drive "$CDIR" -- "$AGENT" "$cmd" --endpoint E --source "cut-$NAME"'):
            with self.subTest(line):
                self.assertEqual(found('a.sh', line + '\n'), [1])
                for c in ('--plain', '--passphrase-file P', '--passphrase-env N', '--passphrase-stdin',
                          '--recovery-key-file R', '"${SKZ_PLAIN_AGENT[@]}"'):
                    self.assertEqual(found('a.sh', f'{line} {c}\n'), [], c)
                # A create's or node B's choice is not the agent's... but
                # --plain is node B's too: --no-encryption is not.
                self.assertEqual(found('a.sh', line + ' --no-encryption\n'), [1])

    def test_continued_lines_and_a_variable_are_followed(self):
        text = ('kp_agent() {\n'
                '    "$CUT_AGENT" rebase --volume "$VOL" --run "$RUN" \\\n'
                '        --skyzfsd "$SKYZFSD" "$@"\n'
                '}\n')
        self.assertEqual(found('a.sh', text), [2])
        self.assertEqual(found('a.sh', text.replace('"$@"', '"$@" "${SKZ_PLAIN_AGENT[@]}"')), [])
        self.assertEqual(found('a.sh', 'k=(--plain)\n' + text.replace('"$@"', '"$@" "${k[@]}"')), [])

    def test_other_commands_and_messages_are_not_judged(self):
        for line in ('timeout 900 env "${ACMD_ENV[@]}" "$AGENT" "$cmd" --volume "$VOL" --run "$RUN" --dir "$ADIR"',
                     'timeout 300 "$AGENT" publish --volume "$VOL" --run "$RUN" --dir "$adir"',
                     'timeout "$BAR_AGENT_S" "$AGENT" zpool --volume "$VOL" -- scrub "$POOL"',
                     'rig_error "skyzfs-agent restore failed: --endpoint E"',
                     'echo "AGENT_BIN=$PWD/target/release/skyzfs-agent" >> "$GITHUB_ENV"'):
            with self.subTest(line):
                self.assertEqual(found('a.sh', line + '\n'), [])

    def test_a_python_argv_is_caught(self):
        text = ('def args(self, cmd, label):\n'
                "    return [self.e['CUT_AGENT'], cmd, '--endpoint', self.e['E'], '--bucket', b,\n"
                "            '--source', s]\n")
        self.assertEqual(found('r.py', text), [2])
        self.assertEqual(found('r.py', text.replace("'--source', s]", "'--source', s] + plain_agent(a)")), [])
        self.assertEqual(found('r.py', text.replace("'--source', s]", "'--source', s, '--plain']")), [])
        literal = "p = subprocess.run([AGENT, 'rebase', '--volume', v])\n"
        self.assertEqual(found('r.py', literal), [1])
        self.assertEqual(found('r.py', literal.replace("v]", "v, '--plain']")), [])
        # Its other commands, and a call of a function named AGENT_..., are not judged.
        self.assertEqual(found('r.py', "p = subprocess.run([AGENT, 'publish', '--volume', v])\n"), [])
        self.assertEqual(found('r.py', "x = AGENT_OF, len(a)\n"), [])


class Python(unittest.TestCase):
    def test_a_node_b_run_is_caught(self):
        text = ('def tool_run(self, args, timeout=600):\n'
                "    rc, out, _ = run([self.tool] + args[:1] + ['--endpoint', self.endpoint, '--bucket', self.bucket]\n"
                '                     + args[1:], timeout)\n'
                '    return rc, out\n')
        self.assertEqual(found('n.py', text), [2])
        self.assertEqual(found('n.py', text.replace("['--endpoint'", "['--plain', '--endpoint'")), [])

    def test_a_node_b_argv_in_an_attribute_is_followed(self):
        text = ('class W:\n'
                '    def __init__(self, nodeb, endpoint):\n'
                "        self.base = ['--endpoint', endpoint]\n"
                '    def run(self, cmd):\n'
                '        return subprocess.run([self.nodeb, cmd] + self.base, timeout=300)\n')
        self.assertEqual(found('w.py', text), [5])
        self.assertEqual(found('w.py', text.replace("['--endpoint'", "['--plain', '--endpoint'")), [])

    def test_skyzfsd_s_and_the_agent_s_argvs_are_not_node_b(self):
        text = ('def f(node, args):\n'
                "    argv = [node.e['CUT_CLONE_SKYZFSD'], 'clone', '--endpoint', e, '--volume', v]\n"
                '    code, out, err = rc.run(argv, 300)\n'
                "    a = run([self.e['CUT_AGENT'], 'restore', '--endpoint', e, '--plain'])\n")
        self.assertEqual(found('k.py', text), [])

    def test_a_python_create_is_caught(self):
        text = "rc, out, _ = run([os.environ['CUT_SKYZFSD'], 'create', '--dir', d, '--endpoint', e])\n"
        self.assertEqual(found('c.py', text), [1])
        self.assertEqual(found('c.py', text.replace("'--endpoint'", "'--no-encryption', '--endpoint'")), [])

    def test_a_docstring_and_an_option_s_definition_are_not_runs(self):
        text = ('"""Usage: x.py copy-bucket --endpoint URL --from B (run(...) of nodeb)"""\n'
                "c.add_argument('--endpoint', required=True)\n")
        self.assertEqual(found('d.py', text), [])


class Tree(unittest.TestCase):
    """The tree as it is: clean, and each choice in it needed."""

    @classmethod
    def setUpClass(cls):
        cwd = os.getcwd()
        os.chdir(ROOT)
        try:
            cls.files = g.default_files()
        finally:
            os.chdir(cwd)

    def text(self, f):
        with open(os.path.join(ROOT, f), encoding='utf-8') as fh:
            return fh.read()

    def test_the_tree_is_clean(self):
        bad = [(f, n) for f in self.files for n in found(f, self.text(f))]
        self.assertEqual(bad, [])
        self.assertGreater(len(self.files), 100)

    def test_the_guard_runs_from_the_root(self):
        p = subprocess.run([sys.executable, os.path.join(HERE, 'encryption_choice_guard.py')],
                           cwd=ROOT, capture_output=True, text=True)
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)

    def test_a_finding_ends_the_guard_with_1(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, 'plant.sh')
            with open(p, 'w') as fh:
                fh.write('"$SKYZFSD" create --dir D --endpoint E --volume V\n')
            r = subprocess.run([sys.executable, os.path.join(HERE, 'encryption_choice_guard.py'), p],
                               capture_output=True, text=True)
            self.assertEqual(r.returncode, 1)
            self.assertIn(f'{p}:1: skyzfsd create', r.stdout)

    def test_every_choice_in_the_tree_is_needed(self):
        """Each "${SKZ_PLAIN_CREATE[@]}", each node B --plain and each
        agent's "${SKZ_PLAIN_AGENT[@]}" or plain_agent(), taken away alone,
        is caught: no site is clean by accident."""
        sites = 0
        for f in self.files:
            if f.startswith('tests/lib/'):
                continue  # the helper's own option lists, not runs
            text = self.text(f)
            if f.endswith('.py'):
                pats = [re.compile(r"'--plain',\s*"), re.compile(r"\s*\+\s*plain_agent\([^\n]*\)")]
            else:
                pats = [re.compile(r'\s?"\$\{SKZ_PLAIN_CREATE\[@\]\}"'), re.compile(r' --plain(?![\w-])'),
                        re.compile(r'\s?"\$\{SKZ_PLAIN_AGENT\[@\]\}"')]
            for pat in pats:
                for m in pat.finditer(text):
                    line = text[text.rfind('\n', 0, m.start()) + 1:].split('\n', 1)[0]
                    if line.lstrip().startswith('#'):
                        continue  # a comment that names the choice
                    planted = text[:m.start()] + text[m.end():]
                    sites += 1
                    with self.subTest(f=f, at=text[:m.start()].count('\n') + 1):
                        self.assertNotEqual(found(f, planted), [])
        # 27 creates, 7 node B runs and 6 agent runs (M4.5f10-rigs),
        # senc's read of its encrypted volume with --plain, which must be
        # refused (S14), and the create and the agent's restore of
        # restore-scale.sh: a site lost or added is a change to this
        # count, made on purpose.
        self.assertEqual(sites, 43)


if __name__ == '__main__':
    unittest.main()
