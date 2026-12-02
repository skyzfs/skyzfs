"""Wrong agents (and a few right ones) on case O and Z, as the files they
would leave, judged by agent_retain_check.py through the unit test's model.
Usage: python3 -I agents.py TESTS_KERNEL_DIR"""
import sys

sys.path.insert(0, sys.argv[1])
import test_agent_retain_check as t  # noqa: E402

rc = t.rc
c1, c2 = t.commit_of('o1'), t.commit_of('o2')


def err(lb, text):
    def ch(m):
        m['O']['err'][lb] = text
    return ch


def out_extra(lb, rnd, item):
    def ch(m):
        m['O']['runs'][lb][rnd].insert(0, item)
    return ch


def raw_out_line(line):
    """A raw line on run's stdout after the forget (out_text cannot make
    a line of two words with kind forgotten/stopped)."""
    def ch(m):
        m['O']['_raw_run'] = line
    return ch


def fdump(edit):
    def ch(m):
        m['O']['files']['forgotten-dump.txt'] = edit(m['O']['files']['forgotten-dump.txt'])
    return ch


def run2_text(text):
    def ch(m):
        m['O']['runs']['run2'][0][0] = ('stopped', 'o1', text)
    return ch


S = [
    # pin_O_run_after: what the run after the forget may say of t1
    ('run after: stderr `report o1 ...` (caught?)', err('run', 'skyzfs-agent: report o1 not-retired: x\n'), 'pin_O_run_after'),
    ('run after: stderr names snap/o1', err('run', 'skyzfs-agent: report snap/o1 not-retired: tried again\n'), 'pin_O_run_after'),
    ('run after: stderr names skzcut@o1', err('run', 'skyzfs-agent: round 1: zfs destroy skzcut@o1 failed\n'), 'pin_O_run_after'),
    ('run after: stderr `o1,` with a comma', err('run', 'skyzfs-agent: names stopped: o1, o3\n'), 'pin_O_run_after'),
    ("run after: stderr `'o1'` quoted", err('run', "skyzfs-agent: report 'o1' not-retired\n"), 'pin_O_run_after'),
    ('run after: stderr `o1;`', err('run', 'skyzfs-agent: stopped o1; retire refused other\n'), 'pin_O_run_after'),
    ('run after: stdout `forgotten o1` (2 words)', None, 'pin_O_run_after'),
    ('run after: stdout `stopped o1` (2 words)', None, 'pin_O_run_after'),
    # judge_forgotten: the record after the forget
    ('forget marks o6 retire=ref', fdump(lambda s: s.replace('published o6 commit', 'published o6 commit', 1)
                                          .replace(f'o6 commit={t.commit_of("o6")} group=9 members=4 at_ms=3 retire=-',
                                                   f'o6 commit={t.commit_of("o6")} group=9 members=4 at_ms=3 retire=ref')),
     'pin_O_forgotten'),
    ('forget changes o6 members', fdump(lambda s: s.replace(f'o6 commit={t.commit_of("o6")} group=9 members=4',
                                                            f'o6 commit={t.commit_of("o6")} group=9 members=1')),
     'pin_O_forgotten'),
    ('forget drops a publish under way', None, 'pin_O_forgotten'),
    ('forget adds a name', fdump(lambda s: s + f'published zz commit={t.commit_of("zz")} group=9 members=4 at_ms=3 retire=-\n'),
     'pin_O_forgotten'),
    # pin_O_stopped: run2's text
    ('run2 stopped text names another found commit', run2_text(f'retire refused other: snap/T names commit {t.commit_of("o9")}, '
                                                                "not the request's; it is left as it is"), 'pin_O_stopped'),
    ('run2 stopped text empty after the prefix', run2_text('retire refused other: '), 'pin_O_stopped'),
]


def raw(m, line):
    m['O']['runs']['run'][0].insert(0, ('raw', line))


orig_out_text = t.out_text


def out_text(rounds):
    out = []
    fixed = []
    for items in rounds:
        keep = []
        for it in items:
            if it[0] == 'raw':
                out.append(it[1])
            else:
                keep.append(it)
        fixed.append(keep)
    text = orig_out_text(fixed)
    return ''.join(ln + '\n' for ln in out) + text


t.out_text = out_text


def two_words(word):
    def ch(m):
        raw(m, f'{word} o1')
    return ch


def under_way_dropped(m):
    line = 'publish o8 phase=asked count=1 group=10 stalls=0 attempts=1 held=yes asked_ms=1 held_until_ms=2 ' \
        'manifest=- commit=- person=- begun_ms=1\n'
    m['O']['files']['stopped-dump.txt'] += line
    # the forgotten dump lacks it: the publish under way dropped by forget


for name, ch, key in S:
    if ch is None:
        if 'forgotten o1' in name:
            ch = two_words('forgotten')
        elif 'stopped o1' in name:
            ch = two_words('stopped')
        elif 'under way' in name:
            ch = under_way_dropped
    st, v, d = t.run(ch)
    bad = {k: x for k, x in v.items() if x not in ('ok', 'INFO', 'CAUGHT')}
    print(f"{'caught' if v.get(key) not in ('ok', None) else 'PASSES'} {name}: exit {st}; {key}={v.get(key)}; "
          f"other non-ok: {sorted(k for k in bad if k != key)}")
