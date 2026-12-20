#!/usr/bin/env python3
"""Every rig and benchmark script gives an explicit choice of encryption
where step M4.5f10 refuses a run without one (M4.5f10-rigs).

f10 makes three kinds of command line exit 2 that today only warn or
read plain:

- `skyzfsd create` with `--endpoint` and none of `--no-encryption`,
  `--passphrase-file`, `--passphrase-env`, `--passphrase-stdin` and
  `--generate-passphrase-file`;
- any `skyzfs-nodeb` command with neither `--plain` nor
  `--passphrase-file`;
- `skyzfs-agent restore`, `browse` and `rebase` with neither `--plain`
  nor a passphrase source (`--passphrase-file`, `--passphrase-env`,
  `--passphrase-stdin`, `--recovery-key-file`).

This guard reads the scripts and fails (exit 1, one line per finding:
FILE:LINE: what) where such a run gives no choice, so that a rig changed
after f10 cannot lose it unseen. `skyzfsd clone` takes no choice (its
encryption follows its source's) and is not judged; nor are the agent's
other commands (publish, run, zpool, ...), which open no volume's key.

Usage: encryption_choice_guard.py [FILE...]
  With no FILE: the files git lists under tests/ and .github/workflows/
  (*.sh, *.py, *.yml), run from the repository's root. Exit 0 clean,
  1 findings, 2 the guard's own error.

How it reads, and its limits (it is a grep with some care, not a shell
or Python parser):

- Shell and workflow files: a line ending in a backslash is joined with
  the next, and an array assignment whose `(` is not closed on its line
  (`x=(` ... `)`) is joined until it is. Lines whose first word is a
  comment are skipped; a `#` later on a line is not stripped. In a
  workflow, a step's `run:` or `- run:` key is taken off its line, so
  that a one-line `run: CMD` is read as a line of a `run: |` block is,
  and a value that is wholly in YAML's single or double quotes is read
  as YAML reads it (its common escapes only; a quoted value followed by
  a comment on its line is read with its quotes, as a limit).
- Python files: the logical lines of the tokenizer (brackets and
  backslashes joined), comments dropped, and a statement that is only a
  string (a docstring) skipped.
- A create is the word `create` after a word naming skyzfsd (`$SKYZFSD`,
  `${CUT_SKYZFSD}`, `.../skyzfsd`; in Python `X_SKYZFSD..., 'create'`)
  in command position: at the start of the line or after `;`, `&&`,
  `||`, `|`, `(`, `{`, `$(`, `!`, `do`, `then`, `else`, `if`, `while`,
  past `timeout N`, `lim N`, `sudo`, `env`, `exec` and `VAR=value`
  words. A create in a message (`rig_error "skyzfsd create failed"`) is
  not in command position and is not judged. A build named by a
  variable without `SKYZFSD` in its name is not seen.
- A node B run, in shell: a word naming node B (`$NODEB`,
  `"${SKZ_NODEB}"`, `.../skyzfs-nodeb`) in command position followed by
  an argument; `"$NODEB"` passed as an argument to another program is
  not a run. A wrapper function (`nodeb() { "$NODEB" "$1" ... "$@"; }`)
  is judged at its body, not at its calls. In Python: a statement that
  calls `run(`, `subprocess.` or `Popen(` and either names node B
  (`nodeb`, `NODEB`) or gives `--endpoint` and names neither skyzfsd
  nor the agent (on the line or in a variable it uses, as below).
- An agent run, in shell: a word naming the agent as a variable or a
  path (`$AGENT`, `"${CUT_AGENT}"`, `.../skyzfs-agent`; not the bare
  word, which is what a message says), anywhere on the line (the rigs
  hand it to a driver after `--`), followed by `restore`, `browse` or
  `rebase`, or by a variable (`"$cmd"`) where the line gives `--endpoint`
  or `--source` (restore's and browse's options; `"$AGENT" "$cmd"
  --volume ...` of publish and the like is not judged). In Python: an
  item naming the agent (`self.e['CUT_AGENT']`) followed by one of the
  three as a string, or by a name where the line gives `--endpoint` or
  `--source`. A rebase whose command word is a variable is not seen.
- A run "gives `--endpoint`" or "gives a choice" where the option is on
  its logical line, or where the line uses a variable (`$x`, `${x[@]}`;
  in Python `x`, `self.x`) that is assigned, anywhere in the same file,
  a value holding the option. A variable assigned in another file (a
  sourced one) is not followed: put the option on the run's line or in
  a variable of its own file. `"${SKZ_PLAIN_CREATE[@]}"`
  (tests/lib/skz-plain.sh) counts as a create's choice, and
  `"${SKZ_PLAIN_AGENT[@]}"` and, in Python, `plain_agent(`
  (restore_check.py) as the agent's.
- Files named test_* are not read: they hold made-up builds and
  patterns, not runs. The guard's own files are not read either.
"""
import io
import os
import re
import subprocess
import sys
import tokenize

CREATE_CHOICES = ('--no-encryption', '--passphrase-file', '--passphrase-env',
                  '--passphrase-stdin', '--generate-passphrase-file')
CREATE_HELPER = 'SKZ_PLAIN_CREATE'
NODEB_CHOICES = ('--plain', '--passphrase-file')
AGENT_CHOICES = ('--plain', '--passphrase-file', '--passphrase-env', '--passphrase-stdin',
                 '--recovery-key-file')

SELF = {'tests/lib/encryption_choice_guard.py', 'tests/lib/test_encryption_choice_guard.py'}


def option_re(name):
    return re.compile(r'(?<![\w-])' + re.escape(name) + r'(?![\w-])')


ENDPOINT = option_re('--endpoint')
CREATE_CHOICE_RES = [option_re(c) for c in CREATE_CHOICES] + [re.compile(r'\b' + CREATE_HELPER + r'\b')]
NODEB_CHOICE_RES = [option_re(c) for c in NODEB_CHOICES]
AGENT_CHOICE_RES = [option_re(c) for c in AGENT_CHOICES] + [re.compile(r'\bSKZ_PLAIN_AGENT\b'),
                                                            re.compile(r'\bplain_agent\(')]
# restore's and browse's options: an agent run whose command word is a
# variable is one of them where the line gives either.
AGENT_PLACED_RES = [ENDPOINT, option_re('--source')]

# A word naming the daemon, then `create`: shell.
SH_CREATE = re.compile(r'''(["']?(?:\$\{?\w*SKYZFSD\w*\}?|[\w./-]*/skyzfsd|\bskyzfsd)["']?)\s+["']?create["']?(?![\w-])''')
# A word naming node B, then an argument: shell.
SH_NODEB = re.compile(r'''(["']?(?:\$\{?\w*NODEB\w*\}?|[\w./-]*/skyzfs-nodeb|\bskyzfs-nodeb)["']?)\s+(?=\S)''')
# Python: an expression naming the daemon, then 'create' as the next item.
PY_CREATE = re.compile(r'''skyzfsd\w*['"\]]*\)?\s*,\s*['"]create['"]''', re.IGNORECASE)
# A word naming the agent, then restore, browse or rebase (group 1), or
# a variable: shell.
SH_AGENT = re.compile(r'''["']?(?:\$\{?\w*AGENT\w*\}?|[\w./-]*/skyzfs-agent)["']?\s+'''
                      r'''(?:["']?(restore|browse|rebase)["']?(?![\w-])|"?\$\{?\w+\}?"?(?=\s|$))''')
# Python: an item naming the agent, then one of the three (group 1) or a name.
PY_AGENT = re.compile(r'''AGENT\w*['"\]]*\)?\s*,\s*(?:['"](restore|browse|rebase)['"]|[A-Za-z_]\w*\b(?!\())''')
PY_RUN = re.compile(r'''\brun\(|\bsubprocess\.|\bPopen\(''')
PY_NODEB = re.compile(r'nodeb', re.IGNORECASE)
PY_OTHER_TOOL = re.compile(r'skyzfsd|AGENT|skyzfs-agent', re.IGNORECASE)

SEPARATOR_END = re.compile(r'''(?:^|[;&|({!]|\$\(|(?:^|\s)(?:do|then|else|if|while|until|elif))$''')
# A wrapper word begins at the start, after a space, or right after a
# separator or bracket (`$(timeout 90 ...`, `(sudo ...`): the separator
# is left for SEPARATOR_END.
WRAPPERS = [re.compile(r'(?<![^\s;&|({!])' + w) for w in (
    r'(?:timeout|lim)\s+\S+$',
    r'(?:sudo|env|exec|nice|command|time)$',
    r'[A-Za-z_]\w*=\S*$',
)]

# The key of a workflow step's one-line command, with its indentation.
YAML_RUN = re.compile(r'^\s*(?:-\s+)?run:\s*')

SH_ASSIGN = re.compile(r'^\s*(?:(?:local|declare|export|readonly)\s+(?:-\w+\s+)*)?([A-Za-z_]\w*)\+?=(.*)$', re.S)
PY_ASSIGN = re.compile(r'^\s*((?:self\.)?[A-Za-z_]\w*)\s*\+?=(?!=)(.*)$', re.S)


def yaml_unquote(value):
    """VALUE as YAML reads it where the whole of it is one single- or
    double-quoted scalar (`'..''..'`, `"..\\"..\\\\.."`; in double quotes
    the escapes of a quote, a backslash, n, t, / and a space); else VALUE
    as it is: a command that begins with a shell quote (`"$NODEB" refs`)
    is a plain scalar, not a quoted one."""
    v = value.strip()
    if len(v) >= 2 and v[0] == v[-1] == "'":
        body = v[1:-1]
        return body.replace("''", "'") if "'" not in body.replace("''", '') else value
    if len(v) >= 2 and v[0] == v[-1] == '"':
        out, i, body = [], 0, v[1:-1]
        escapes = {'"': '"', '\\': '\\', 'n': '\n', 't': '\t', '/': '/', ' ': ' '}
        while i < len(body):
            c = body[i]
            if c == '"':
                return value  # the scalar ends before the line does
            if c == '\\':
                if i + 1 == len(body) or body[i + 1] not in escapes:
                    return value
                out.append(escapes[body[i + 1]])
                i += 2
                continue
            out.append(c)
            i += 1
        return ''.join(out)
    return value


def yaml_run(line):
    """A workflow's logical LINE with a step's `run:` or `- run:` key and
    its indentation taken off, and the value out of YAML's quotes."""
    m = YAML_RUN.match(line)
    return yaml_unquote(line[m.end():]) if m else line


def in_command_position(prefix):
    """Whether a word that follows PREFIX on a logical line is where a
    command begins."""
    if prefix and not prefix[-1].isspace() and prefix[-1] not in ';&|({!':
        return False  # inside a word: `VAR="$PWD/.../skyzfs-nodeb"`
    p = prefix.rstrip()
    for _ in range(20):
        if SEPARATOR_END.search(p):
            return True
        for w in WRAPPERS:
            m = w.search(p)
            if m:
                p = p[:m.start()].rstrip()
                break
        else:
            return False
    return False


def shell_lines(text):
    """[(first line number, logical line)] of a shell script or workflow."""
    out = []
    lines = text.split('\n')
    i = 0
    while i < len(lines):
        start = i + 1
        line = lines[i]
        i += 1
        if line.lstrip().startswith('#'):
            continue
        parts = [line]
        while True:
            cur = parts[-1]
            if cur.endswith('\\') and i < len(lines):
                parts[-1] = cur[:-1]
                parts.append(lines[i])
                i += 1
                continue
            joined = ' '.join(parts)
            if re.search(r'^\s*(?:local\s+)?\w+\+?=\(', joined) and joined.count('(') > joined.count(')') \
                    and i < len(lines) and len(parts) < 200:
                nxt = lines[i]
                i += 1
                if not nxt.lstrip().startswith('#'):
                    parts.append(nxt)
                continue
            break
        out.append((start, ' '.join(parts)))
    return out


def python_lines(text):
    """[(first line number, logical line)] of a Python file, comments
    dropped and docstrings skipped. A file that does not tokenize is
    read as shell is."""
    out = []
    try:
        toks = list(tokenize.generate_tokens(io.StringIO(text).readline))
    except (tokenize.TokenError, IndentationError, SyntaxError):
        return shell_lines(text)
    cur, start, kinds, end = [], None, [], None
    skip = {tokenize.COMMENT, tokenize.NL, tokenize.INDENT, tokenize.DEDENT, tokenize.ENCODING}
    for t in toks:
        if t.type in skip:
            continue
        if t.type in (tokenize.NEWLINE, tokenize.ENDMARKER):
            if cur and kinds != [tokenize.STRING] * len(kinds):
                out.append((start, ''.join(cur)))
            cur, start, kinds, end = [], None, [], None
            continue
        if start is None:
            start = t.start[0]
        elif t.start != end:
            cur.append(' ')  # whitespace or a line break in the source
        cur.append(t.string)
        kinds.append(t.type)
        end = t.end
    return out


def variables(lines, python):
    """{name: the text of every value assigned to it} over LINES."""
    found = {}
    pat = PY_ASSIGN if python else SH_ASSIGN
    for _, line in lines:
        m = pat.match(line)
        if m:
            found[m.group(1)] = found.get(m.group(1), '') + ' ' + m.group(2)
    return found


def uses(line, name, python):
    if python:
        return re.search(r'(?<![\w.])' + re.escape(name) + r'\b', line) is not None
    return re.search(r'\$\{?' + re.escape(name) + r'\b', line) is not None


def gives(line, res, values, python):
    """Whether LINE, or a variable it uses, holds one of RES."""
    if any(r.search(line) for r in res):
        return True
    return any(any(r.search(v) for r in res) and uses(line, n, python) for n, v in values.items())


def check_text(path, text):
    """[(line, what)] of TEXT, read as PATH's kind."""
    python = path.endswith('.py')
    lines = python_lines(text) if python else shell_lines(text)
    if path.endswith(('.yml', '.yaml')):
        # A step's one-line `run: CMD` or `- run: CMD`: CMD begins a
        # command, as a line of a `run: |` block does; in YAML's quotes,
        # the command is what YAML reads from them.
        lines = [(n, yaml_run(line)) for n, line in lines]
    values = variables(lines, python)
    found = []
    for n, line in lines:
        agent_ms = list((PY_AGENT if python else SH_AGENT).finditer(line))
        if not python:  # not inside a word: `X="$PWD/.../skyzfs-agent"`
            agent_ms = [m for m in agent_ms
                        if m.start() == 0 or line[m.start() - 1].isspace() or line[m.start() - 1] in ';&|({!']
        agent = any(m.group(1) or gives(line, AGENT_PLACED_RES, values, python) for m in agent_ms)
        if python:
            create = bool(PY_CREATE.search(line))
            nodeb = bool(PY_RUN.search(line)) and (
                bool(PY_NODEB.search(line))
                or (gives(line, [ENDPOINT], values, True) and not gives(line, [PY_OTHER_TOOL], values, True)))
        else:
            create = any(in_command_position(line[:m.start()]) for m in SH_CREATE.finditer(line))
            nodeb = any(in_command_position(line[:m.start()]) for m in SH_NODEB.finditer(line))
        if create and gives(line, [ENDPOINT], values, python) \
                and not gives(line, CREATE_CHOICE_RES, values, python):
            found.append((n, 'skyzfsd create with --endpoint and no choice of encryption '
                             '(--no-encryption, a passphrase source, or "${SKZ_PLAIN_CREATE[@]}")'))
        if nodeb and not gives(line, NODEB_CHOICE_RES, values, python):
            found.append((n, 'skyzfs-nodeb run with neither --plain nor --passphrase-file'))
        if agent and not gives(line, AGENT_CHOICE_RES, values, python):
            found.append((n, 'skyzfs-agent restore, browse or rebase with neither --plain nor a passphrase '
                             'source ("${SKZ_PLAIN_AGENT[@]}" or plain_agent())'))
    return found


def default_files():
    out = subprocess.run(['git', 'ls-files', '--', 'tests', '.github/workflows'],
                         capture_output=True, text=True, check=True).stdout.split('\n')
    return [f for f in out if f.endswith(('.sh', '.py', '.yml', '.yaml'))
            and not os.path.basename(f).startswith('test_') and f not in SELF]


def main(argv):
    try:
        files = argv or default_files()
    except (OSError, subprocess.CalledProcessError) as e:
        print(f'encryption_choice_guard: cannot list the files: {e}', file=sys.stderr)
        return 2
    bad = 0
    for f in files:
        try:
            with open(f, encoding='utf-8', errors='replace') as fh:
                text = fh.read()
        except OSError as e:
            print(f'encryption_choice_guard: {f}: {e}', file=sys.stderr)
            return 2
        for n, what in check_text(f, text):
            print(f'{f}:{n}: {what}')
            bad += 1
    if bad:
        print(f'encryption_choice_guard: {bad} run(s) with no choice of encryption; '
              'step M4.5f10 refuses them (exit 2)', file=sys.stderr)
        return 1
    print(f'encryption_choice_guard: {len(files)} files, every run gives its choice')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
