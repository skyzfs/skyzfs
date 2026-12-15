#!/usr/bin/env python3
"""The kill courses of the restore rig (M3.5b): the agent's restore and
browse killed at each of its points, and at each step of the undo, and
what the next run in the same work directory finds and undoes.

The agent (a test-hooks build) takes `--kill-at POINT` and kills itself
right after POINT, with the line `skyzfs-agent: test hook --kill-at:
killed at POINT` on stderr. It writes its record (WORK/restore, binary)
at record:begun, record:cloned (once `skyzfsd clone` has ended 0),
record:log-add and record:done, and says each with
`fact record STATE GUID`, GUID the pool's new one. A run that finds a
record of state begun, cloned or log-add undoes it first (`undo found CMD
STATE`, then one line per undo step, `undo record` last) and goes on with
its own restore; one that finds a done record is refused with exit 5 and
touches nothing; `--undo-done` (test hooks) undoes a done record too.

A course is a list of runs in one work directory, altroot, pool, clone
and log. Its kinds (COURSES):
- kill: run 1 killed at P before done; run 2 plain undoes and restores.
- done: run 1 killed at record:done or step:mount; run 2 plain is
  refused and changes nothing; run 3 with --undo-done undoes and restores
  (the control that a done record can be undone at all).
- undo: run 1 killed at step:log; run 2 killed at undo:X; run 3 plain
  finishes the undo and restores.
- leak_same (k_leak_same): run 1 killed at record:begun (the clone is not
  made yet); `skyzfsd clone` is run by hand under the name the run uses,
  in its work directory, as if the kill had come after it ended and
  before the record said cloned; run 2 plain undoes the begun record
  without a word of a clone (it does not delete what the record does not
  name) and restores, taking the leaked clone again.
- leak_other (k_leak_other): another work directory's run is killed after
  its clone is served (step:clone) and its serve ended, so that the name
  has been served; run 1 in this work directory is killed at
  record:begun with the same clone name; run 2 plain undoes without a
  word of a clone, is refused by `skyzfsd clone` (the name is another's)
  and its own failure is undone again without one; the other's clone is
  still there (`skyzfsd delete --clone` by hand deletes it, and does not
  say `nothing to delete`).
- ctl_k_skipped: run 1 killed at step:log; run 2 in a fresh work directory
  with a new pool, which finds no record and undoes nothing: the
  inventory must find run 1's pool by its GUID (CAUGHT).

Each run's lines are judged (judge_course) and, after the last run, what
is left (inventory): no pool with the killed run's GUID, one serve of the
work directory's volume, every mount under the altroot the pool's, and
for a restore the log's labels naming the new GUID. A course whose last
run did not end as a first restore is FAILED with the restore's own
judge's words.
"""
import json
import os
import re
import signal
import time

KILL_LINE = 'skyzfs-agent: test hook --kill-at: killed at {point}'
# The exit status a shell gives a process that SIGKILL ended.
KILLED = 137

# The points in the order a run passes them (a step left out by --skip has
# none), each with the state of the record it leaves.
RESTORE_POINTS = (
    ('record:begun', 'begun'), ('record:cloned', 'cloned'), ('step:resolve', 'cloned'),
    ('step:clone', 'cloned'), ('step:rewrite', 'cloned'), ('step:import', 'cloned'),
    ('record:log-add', 'log-add'), ('step:log', 'log-add'), ('step:holds', 'log-add'),
    ('step:members', 'log-add'), ('step:aside', 'log-add'), ('step:destroys', 'log-add'),
    ('step:renames', 'log-add'), ('step:properties', 'log-add'), ('step:rollback', 'log-add'),
    ('record:done', 'done'), ('step:mount', 'done'))
BROWSE_POINTS = (
    ('record:begun', 'begun'), ('record:cloned', 'cloned'), ('step:resolve', 'cloned'),
    ('step:clone', 'cloned'), ('step:rewrite', 'cloned'), ('step:import', 'cloned'),
    ('record:done', 'done'), ('step:mount', 'done'))
POINTS = {'restore': RESTORE_POINTS, 'browse': BROWSE_POINTS}
STATES = {'restore': ('begun', 'cloned', 'log-add', 'done'), 'browse': ('begun', 'cloned', 'done')}
# The undo's steps, in order, each with its point and its line's word.
UNDO_STEPS = ('unmount', 'export', 'labelclear', 'serve', 'work', 'delete', 'record')
UNDO_WORD = {'delete': 'clone'}

# A pull request's set: each state of each command, the first and last
# step of an undo, and the control.
PR_SET = ('k_leak_same', 'k_leak_other', 'k_restore_record-begun', 'k_restore_record-cloned', 'k_restore_step-import', 'k_restore_record-log-add', 'k_restore_step-log',
          'k_restore_step-rollback', 'k_restore_record-done', 'k_restore_step-mount',
          'k_browse_record-begun', 'k_browse_record-cloned', 'k_browse_step-import', 'k_browse_record-done',
          'k_undo_export', 'k_undo_delete', 'k_undo_record', 'ctl_k_skipped')


def key_of(cmd, point):
    return f'k_{cmd}_{point.replace(":", "-")}'


def courses():
    """[(key, kind, cmd, point, runs)], runs a list of extra arguments per
    run; every course of the matrix, in a fixed order."""
    out = []
    for cmd in ('restore', 'browse'):
        for point, state in POINTS[cmd]:
            if state == 'done':
                out.append((key_of(cmd, point), 'done', cmd, point,
                            [['--kill-at', point], [], ['--undo-done']]))
            else:
                out.append((key_of(cmd, point), 'kill', cmd, point, [['--kill-at', point], []]))
    # Each undo step reaches its point whether or not it had anything to
    # do (an unmount of nothing before done included).
    for step in UNDO_STEPS:
        out.append((f'k_undo_{step}', 'undo', 'restore', f'undo:{step}',
                    [['--kill-at', 'step:log'], ['--kill-at', f'undo:{step}'], []]))
    out.append(('ctl_k_skipped', 'skipped', 'restore', 'step:log', [['--kill-at', 'step:log'], []]))
    # The window before the record says cloned (M3.5b, undo.rs): a clone
    # that skyzfsd made and the record does not name is leaked, never
    # deleted by the undo, and a run in the same work directory takes it
    # again; one under the name of another work directory's is never
    # deleted either.
    out.append(('k_leak_same', 'leak_same', 'restore', 'record:begun', [['--kill-at', 'record:begun'], []]))
    out.append(('k_leak_other', 'leak_other', 'restore', 'record:begun', [['--kill-at', 'record:begun'], []]))
    return out


def chosen(spec):
    """The courses SPEC names: 'all' (the default), 'pr' (PR_SET), 'none', or keys separated by
    spaces or commas. -> (courses, [unknown keys])."""
    every = courses()
    spec = (spec or 'all').strip()
    if spec == 'all':
        return every, []
    if spec == 'none':
        return [], []
    want = PR_SET if spec == 'pr' else [k for k in re.split(r'[\s,]+', spec) if k]
    keys = {c[0] for c in every}
    return [c for c in every if c[0] in want], [k for k in want if k not in keys]


def state_at(cmd, point):
    for p, s in POINTS[cmd]:
        if p == point:
            return s
    raise ValueError(f'{point} is not a point of {cmd}')


def at_or_after(cmd, point, step):
    names = [p for p, _s in POINTS[cmd]]
    return names.index(point) >= names.index(step)


RECORD = re.compile(r'^fact record (\S+) (\S+)\s*$')


def records(out):
    """[(state, guid)] of the run's `fact record` lines."""
    return [(m.group(1), m.group(2)) for m in map(RECORD.match, out.splitlines()) if m]


def undo_lines(out):
    """The run's undo: (found, [(step, rest)]), found the state named by
    `undo found CMD STATE` (None where there is none) and the steps' lines
    after it, by their word."""
    found, steps = None, []
    for ln in out.splitlines():
        w = ln.split(None, 3)
        if len(w) >= 4 and w[:2] == ['undo', 'found']:
            found = (w[2], w[3].strip())
        elif len(w) >= 2 and w[0] == 'undo' and found is not None:
            steps.append((w[1], ' '.join(w[2:])))
    return found, steps


# What the driver's wrapper shell (restore_check.drive, `sh -c`) writes on
# the same standard error once its child was ended by SIGKILL; it comes
# after all of the agent's own lines.
SHELL_KILLED = 'Killed'


def last_err_line(err):
    """The agent's last line on standard error: the last non-empty line,
    the wrapper shell's SHELL_KILLED after it left out."""
    lines = [ln.strip() for ln in err.splitlines() if ln.strip()]
    if lines and lines[-1] == SHELL_KILLED:
        lines.pop()
    return lines[-1] if lines else ''


def judge_killed(r, cmd, point):
    """What run R, killed at POINT, did wrong: [] when it ended KILLED with
    the kill line last, and its record lines are those of the points up to
    POINT, with one GUID. -> (bad, guid)."""
    bad = []
    if r['rc'] != KILLED:
        bad.append(f'exit {r["rc"]}, want {KILLED} (killed at {point}): {last_err_line(r["err"])[:200]}')
    want_line = KILL_LINE.format(point=point)
    if last_err_line(r['err']) != want_line:
        bad.append(f'its last stderr line is "{last_err_line(r["err"])[:200]}", want "{want_line}"')
    recs = records(r['out'])
    states = [s for s, _g in recs]
    order = STATES[cmd]
    if point.startswith('undo:'):
        want = []
    else:
        want = list(order[:order.index(state_at(cmd, point)) + 1])
    if states != want:
        bad.append(f'record lines {" ".join(states) or "none"}, want {" ".join(want)}')
    guids = {g for _s, g in recs}
    if len(guids) > 1:
        bad.append(f'record lines name {len(guids)} GUIDs: {" ".join(sorted(guids))}')
    return bad, (next(iter(guids)) if len(guids) == 1 else None)


def expect_undo(cmd, point, state, done_steps=()):
    """{step: want} of the undo of a run killed at POINT (state STATE):
    'line' where the step must print a line, 'none' where it must print
    none, 'serve0' or 'serve1' (`undo serve 0` or `undo serve N PID...`
    with N >= 1), 'deleted' or 'gone' for the clone. Serve, work and
    record always print a line (the agent's words, 222d154). The step
    resolve makes the clone (skyzfsd clone) and the record at `cloned`
    follows it at once (record:cloned), and clone starts its serve. The
    undo deletes the clone only where the record reached `cloned` (M3.5b,
    #234: a clone of the record's name may be another's), so before it the
    undo prints no `undo clone` line; where it did, `deleted`.
    DONE_STEPS were finished by an undo killed after them."""
    e = {'unmount': 'line' if point == 'step:mount' else 'none',
         'export': 'line' if at_or_after(cmd, point, 'step:import') else 'none',
         'labelclear': 'line' if cmd == 'restore' and at_or_after(cmd, point, 'step:log') else 'none',
         'serve': 'serve1' if at_or_after(cmd, point, 'step:clone') else 'serve0',
         'work': 'line',
         'delete': 'deleted' if at_or_after(cmd, point, 'record:cloned') else 'none',
         'record': 'line'}
    for s in done_steps:
        if s in ('unmount', 'export', 'labelclear'):
            e[s] = 'none'
        elif s == 'serve':
            e[s] = 'serve0'
        elif s == 'delete':
            e[s] = 'gone'
    return e


def judge_undo(r, cmd, point, state, done_steps=(), killed_at=None):
    """What the undo in run R (of a run killed at POINT, its record STATE)
    did wrong. KILLED_AT: the undo step run R was killed after (its lines
    end there)."""
    bad = []
    found, steps = undo_lines(r['out'])
    if found != (cmd, state):
        bad.append(f'undo found {" ".join(found) if found else "nothing"}, want {cmd} {state}')
        return bad
    words = [UNDO_WORD.get(s, s) for s in UNDO_STEPS]
    seen = [w for w, _rest in steps]
    if seen != sorted(seen, key=lambda w: words.index(w) if w in words else len(words)) or \
            any(w not in words for w in seen):
        bad.append(f'undo lines {" ".join(seen)}, want them in the order {" ".join(words)}')
    e = expect_undo(cmd, point, state, done_steps)
    last = UNDO_STEPS.index(killed_at) if killed_at else len(UNDO_STEPS) - 1
    for i, s in enumerate(UNDO_STEPS):
        w = UNDO_WORD.get(s, s)
        mine = [rest for x, rest in steps if x == w]
        want = e[s] if i <= last else 'none'
        if want == 'line' and not mine:
            bad.append(f'no undo {w} line')
        elif want in ('serve0', 'serve1'):
            n = mine[0].split()[0] if len(mine) == 1 and mine[0].split() else ''
            if not n.isdigit() or (int(n) == 0) != (want == 'serve0'):
                bad.append(f'undo serve {" | ".join(mine) or "no line"}, want '
                           + ('0' if want == 'serve0' else 'N >= 1 PID...'))
        elif want == 'none' and mine:
            bad.append(f'undo {w} {mine[0][:120]}: want no such line')
        elif want in ('deleted', 'gone') and mine != [want]:
            bad.append(f'undo clone {" ".join(mine) or "no line"}, want {want}')
    if not killed_at and (not seen or seen[-1] != 'record'):
        bad.append(f'the undo\'s last line is {seen[-1] if seen else "none"}, want record')
    return bad


REFUSED_DONE = re.compile(r'the work directory holds the record of a (restore|browse) of snap/(\S+) into the pool '
                          r'(\S+) that reached its mount step')


def judge_refused(r, cmd, t, pool, before, after):
    """A plain run after a done record: exit 5 with the words, and
    nothing changed (BEFORE and AFTER, inventories)."""
    bad = []
    if r['rc'] != 5:
        bad.append(f'exit {r["rc"]}, want 5: {last_err_line(r["err"])[:200]}')
    m = REFUSED_DONE.search(r['err'])
    if not m:
        bad.append(f'no "{REFUSED_DONE.pattern}" in its stderr: {" ".join(r["err"].split())[:300]}')
    elif m.groups() != (cmd, t, pool):
        bad.append(f'refused for a {m.group(1)} of snap/{m.group(2)} into {m.group(3)}, want {cmd} of snap/{t} '
                   f'into {pool}')
    if undo_lines(r['out'])[0] is not None:
        bad.append('it undid')
    if before != after:
        bad.append(f'it changed what was there: before {before}, after {after}')
    return bad


def judge_left(inv, cmd, pool, g_old, g_new, work):
    """What is left after the course's last run (INV, inventory()):
    [] when no pool has the killed run's GUID G_OLD, the pool POOL has
    G_NEW, one serve of WORK's volume runs, every mount under the
    altroot is POOL's, and (a restore) the log's labels name G_NEW."""
    bad = []
    if g_old is not None and str(g_old) in inv['pools'].values():
        name = [n for n, g in inv['pools'].items() if g == str(g_old)][0]
        bad.append(f'the killed run\'s pool (GUID {g_old}) is still imported as {name}')
    if g_new is not None and inv['pools'].get(pool) != str(g_new):
        bad.append(f'{pool} has GUID {inv["pools"].get(pool, "none (not imported)")}, want {g_new}')
    serves = inv['serves'].get(work, [])
    if len(serves) != 1:
        bad.append(f'{len(serves)} serves of {work}/vol, want 1: pids {" ".join(map(str, serves))}')
    stray = [f'{src} on {mp}' for src, mp in inv['mounts'] if not (src == pool or src.startswith(pool + '/')
                                                                   or src.startswith(pool + '@'))]
    if stray:
        bad.append('mounts under the altroot not of ' + pool + ': ' + '; '.join(stray[:5]))
    if cmd == 'restore' and g_new is not None:
        if not inv['log_guids']:
            # A log with no labels read (zdb failed, or the log is gone) is not a log that names G_NEW.
            bad.append(f'the log has no labels to read, want them to name {g_new}')
        elif set(inv['log_guids']) != {str(g_new)}:
            bad.append(f'the log\'s labels name pool GUIDs {" ".join(sorted(set(inv["log_guids"])))}, want {g_new}')
    return bad


def parse_pools(text):
    """{name: guid} of `zpool list -H -p -o name,guid`."""
    out = {}
    for ln in text.splitlines():
        p = ln.split('\t')
        if len(p) == 2 and p[1].strip().isdigit():
            out[p[0]] = p[1].strip()
    return out


def parse_label_guids(text):
    """The pool_guid values of `zdb -l`'s labels."""
    return re.findall(r'^\s*pool_guid: (\d+)\s*$', text, re.M)


def serves_of(procs, works):
    """{work: [pid]} of the processes (pid, argv list) that serve
    WORK/vol: `skyzfsd serve --dir WORK/vol`, as the agent's undo finds
    them."""
    out = {w: [] for w in works}
    for pid, argv in procs:
        if len(argv) >= 4 and argv[0].endswith('skyzfsd') and argv[1] == 'serve':
            for i, a in enumerate(argv[:-1]):
                if a == '--dir':
                    d = argv[i + 1].rstrip('/')
                    for w in works:
                        if d == w.rstrip('/') + '/vol':
                            out[w].append(pid)
    return out


# ---- the runs, on node A's machine (main of restore_check.py) ----

def procs():
    """[(pid, argv)] of the running processes."""
    out = []
    for d in os.listdir('/proc'):
        if not d.isdigit():
            continue
        try:
            with open(f'/proc/{d}/cmdline', 'rb') as fh:
                argv = [a.decode(errors='replace') for a in fh.read().split(b'\0') if a]
        except OSError:
            continue
        if argv:
            out.append((int(d), argv))
    return out


def inventory(rc, alt, works, log):
    """What is there: pools {name: guid}, serves {work: [pid]}, mounts
    [(source, place)] under ALT, the pool GUIDs of LOG's labels."""
    code, out, err = rc.run(['zpool', 'list', '-H', '-p', '-o', 'name,guid'], 60)
    if code:
        raise rc.RigError(f'zpool list: exit {code}: {rc.flat(err)[-200:]}')
    with open(rc.MOUNTS, errors='replace') as fh:
        rows = rc.mount_rows(fh.read())
    a = alt.rstrip('/')
    mounts = sorted((r[0], r[1]) for r in rows if r[1] == a or r[1].startswith(a + '/'))
    guids = []
    if log and os.path.exists(log):
        guids = parse_label_guids(rc.run(['zdb', '-l', log], 60)[1])
    return {'pools': parse_pools(out), 'serves': serves_of(procs(), works), 'mounts': mounts, 'log_guids': guids}


def sweep(rc, pools_by_guid, works):
    """After a course: the pools whose GUID a killed run made, under any
    name, exported, and every serve of WORKS' volumes ended. -> [what
    failed]."""
    bad = []
    code, out, _e = rc.run(['zpool', 'list', '-H', '-p', '-o', 'name,guid'], 60)
    for name, g in (parse_pools(out) if code == 0 else {}).items():
        if g in pools_by_guid:
            if rc.clean(name, '/nonexistent', '/nonexistent', 'sweep'):
                bad.append(f'exporting {name} (GUID {g}) failed')
    for _w, pids in serves_of(procs(), works).items():
        for pid in pids:
            try:
                os.kill(pid, signal.SIGKILL)
            except OSError:
                pass
    end = time.monotonic() + 30
    while time.monotonic() < end and any(serves_of(procs(), works).values()):
        time.sleep(0.25)
    if any(serves_of(procs(), works).values()):
        bad.append('a serve of the course outlived SIGKILL')
    return bad


def first_restore(rc, f, r, cmd, pool, alt, seen):
    """What the course's last run did wrong as a first restore or browse:
    exit 0, its record lines whole, the restore's or browse's own judge.
    -> (bad, its GUID)."""
    bad = []
    if r['rc'] != 0:
        bad.append(f'the last run ended {r["rc"]}, want 0: {last_err_line(r["err"])[:200]}')
    recs = records(r['out'])
    states = [s for s, _g in recs]
    if states != list(STATES[cmd]):
        bad.append(f'the last run\'s record lines {" ".join(states) or "none"}, want {" ".join(STATES[cmd])}')
    guids = {g for _s, g in recs}
    if seen is not None:
        if cmd == 'restore':
            judged = rc.judge_restore(f, dict(seen, early=[]), pool, alt)[0]
        else:
            judged = rc.judge_browse(f, seen, pool, alt)
            judged = judged[0] if isinstance(judged, tuple) else judged
        bad += [f'{k}: {"; ".join(v)[:200]}' for k, v in sorted(judged.items()) if v]
    return bad, (next(iter(guids)) if len(guids) == 1 else None)


def loop_log(rc, node, label):
    """(file, loop device) of a new log device for a restore LABEL: a
    block device and not the file itself, since the agent refuses to
    restore beside an imported pool with a leaf that is not one (run
    47501445104: run 1's pool, killed with a file log, made run 2 of
    ctl_k_skipped refused)."""
    img = node.log(label)
    code, out, err = rc.run(['losetup', '--find', '--show', img], 60)
    if code or not out.strip().startswith('/dev/loop'):
        os.unlink(img)
        raise rc.RigError(f'losetup of {img}: exit {code}: {rc.flat(err or out)[-200:]}')
    return img, out.strip()


def run_course(rc, node, f, t, course, n):
    """Run COURSE (courses()) on NODE with pool skzkN. -> (key, verdict,
    detail)."""
    key, kind, cmd, point, runs = course
    if kind == 'leak_other':
        return run_leak_other(rc, node, f, t, course, n)
    pool = f'skzk{n}'
    alt = os.path.join(node.alts, key)
    work = os.path.join(node.work, f'ra-{key}')
    works = [work]
    os.makedirs(alt, exist_ok=True)
    logs = [loop_log(rc, node, key)] if cmd == 'restore' else []
    log = logs[0][1] if logs else None
    rs, invs = [], []
    guids = set()
    try:
        for i, extra in enumerate(runs):
            w, p, lg, name = work, pool, log, key
            if kind == 'skipped' and i == 1:
                # The control: a fresh work directory and a new pool, which
                # find no record and undo nothing.
                # A clone's name of its own: run 1's is left in the store.
                w, p, name = os.path.join(node.work, f'ra-{key}-2'), f'skzk{n}b', f'{key}-2'
                works.append(w)
                if cmd == 'restore':
                    logs.append(loop_log(rc, node, f'{key}-2'))
                    lg = logs[-1][1]
            args = node.args(cmd, name, p, t, alt, w) + (['--log', lg] if lg else []) + extra
            label = f'{key}.{i + 1}'
            rc.drive(node.cdir, label, [], args)
            r = rc.run_files(node.cdir, label)
            rs.append(r)
            guids |= {g for _s, g in records(r['out'])}
            invs.append(inventory(rc, alt, works, lg))
            if kind == 'leak_same' and i == 0:
                clone_by_hand(rc, node, args, t, w)
        seen = (rc.seen_restore if cmd == 'restore' else rc.seen_browse)(
            pool if kind != 'skipped' else f'skzk{n}b', alt)
        with open(os.path.join(node.cdir, f'seen-{key}.json'), 'w') as fh:
            json.dump({'seen': seen, 'inventories': invs}, fh)
        return (key,) + judge_course(rc, f, t, course, pool, work, rs, invs, seen)
    finally:
        bad = []
        for w, p, lb in ((work, pool, key), (os.path.join(node.work, f'ra-{key}-2'), f'skzk{n}b', f'{key}-2')):
            bad += rc.clean(p, w, node.cdir, lb)
        bad += sweep(rc, guids, works)
        for img, loop in logs:
            code, _o, err = rc.run(['losetup', '-d', loop], 60)
            if code:
                bad.append(f'losetup -d {loop}: exit {code}: {rc.flat(err)[-120:]}')
            if os.path.exists(img):
                os.unlink(img)
        if bad:
            raise rc.RigError(f'cleaning up {key} failed: {"; ".join(bad)}')


def option(args, name):
    """The value of the option NAME in the agent's command line ARGS."""
    return args[args.index(name) + 1]


def clone_by_hand(rc, node, args, t, work):
    """`skyzfsd clone` as the agent runs it (system.rs, make_clone), for
    the agent command line ARGS, into WORK's volume directory: the clone
    a kill leaves between the end of skyzfsd clone and the record that
    says cloned. A refusal is the rig's error, not a verdict."""
    argv = [node.e['CUT_CLONE_SKYZFSD'], 'clone', '--dir', os.path.join(work, 'vol'),
            '--endpoint', option(args, '--endpoint'), '--bucket', option(args, '--bucket'),
            '--volume', option(args, '--clone'), '--from', option(args, '--source'), '--snapshot', t,
            '--manifest-out', os.path.join(work, 'manifest'), '--run-dir', option(args, '--run-dir')]
    code, out, err = rc.run(argv, 300)
    if code:
        raise rc.RigError(f'skyzfsd clone by hand ({option(args, "--clone")}): exit {code}: '
                          f'{rc.flat(err or out)[-300:]}')
    for x in judge_hand_clone(work, out):
        raise rc.RigError(f'skyzfsd clone by hand ({option(args, "--clone")}): {x}')


def judge_hand_clone(work, out):
    """What the by-hand clone did not do: [] when it said its line (the
    clone's) and wrote the manifest into WORK, so that a clone is there for
    the next run to find. Without it the course would pass with no clone
    made."""
    bad = []
    if not out.strip():
        bad.append('it said nothing')
    try:
        if os.path.getsize(os.path.join(work, 'manifest')) == 0:
            bad.append('the manifest it wrote is empty')
    except OSError as e:
        bad.append(f'it left no manifest: {e}')
    return bad


def delete_clone_by_hand(rc, node, args):
    """`skyzfsd delete --clone`, as the undo runs it. -> (exit status,
    output)."""
    argv = [node.e['CUT_CLONE_SKYZFSD'], 'delete', '--clone', '--endpoint', option(args, '--endpoint'),
            '--bucket', option(args, '--bucket'), '--volume', option(args, '--clone'),
            '--from', option(args, '--source')]
    code, out, err = rc.run(argv, 300)
    return code, out if code == 0 else err


NOTHING_TO_DELETE = 'nothing to delete'


def clone_lines(r):
    """The undo's `clone` lines in run R's output, as `deleted` or `gone`."""
    return [rest for w, rest in undo_lines(r['out'])[1] if w == 'clone']


def judge_leak_other(rs, deleted, sources):
    """What the course k_leak_other did wrong. RS: the runs in the order
    the course makes them: [0] the other work directory's, killed at
    step:clone; [1] this one's, killed at record:begun; [2] this one's
    plain run, whose clone is refused. DELETED: (exit status, output) of
    the by-hand `skyzfsd delete --clone` of the other's clone afterwards.
    SOURCES: {name: GUID} of the course's pools still imported after the
    last run."""
    bad = []
    bad += [f'other run: {x}' for x in judge_killed(rs[0], 'restore', 'step:clone')[0]]
    bad += [f'run 1: {x}' for x in judge_killed(rs[1], 'restore', 'record:begun')[0]]
    r = rs[2]
    if r['rc'] in (0, KILLED) or not isinstance(r['rc'], int):
        bad.append(f'run 2 ended {r["rc"]}, want the refusal of skyzfsd clone (not 0)')
    elif 'served' not in r['err']:
        bad.append(f'run 2\'s words do not say the name was served: {" ".join(r["err"].split())[-250:]}')
    found, steps = undo_lines(r['out'])
    if found != ('restore', 'begun'):
        bad.append(f'run 2: undo found {" ".join(found) if found else "nothing"}, want restore begun')
    if clone_lines(r):
        bad.append(f'run 2: the undo said {" | ".join(clone_lines(r))} of a clone that no record named')
    states = [s for s, _g in records(r['out'])]
    if states != ['begun']:
        bad.append(f'run 2\'s record lines {" ".join(states) or "none"}, want begun alone (the clone is refused '
                   'before the record says cloned)')
    if deleted[0] != 0:
        bad.append(f'the other work directory\'s clone: skyzfsd delete --clone ended {deleted[0]}: '
                   f'{" ".join(str(deleted[1]).split())[:200]}')
    elif str(deleted[1]).lstrip().startswith(NOTHING_TO_DELETE):
        bad.append('the other work directory\'s clone was gone before its own delete: something deleted it')
    bad += [f'a pool of the course is still imported: {n}' for n in sorted(sources)]
    return bad


def run_leak_other(rc, node, f, t, course, n):
    """The course k_leak_other (see the module's docs). -> (key, verdict,
    detail)."""
    key, _kind, cmd, _point, _runs = course
    pool, other_pool = f'skzk{n}', f'skzk{n}b'
    alt = os.path.join(node.alts, key)
    work, other = os.path.join(node.work, f'ra-{key}'), os.path.join(node.work, f'ra-{key}-2')
    works = [work, other]
    name = f'{key}-2'  # the clone's name of the other: this work directory's runs take it too
    os.makedirs(alt, exist_ok=True)
    logs = [loop_log(rc, node, key), loop_log(rc, node, name)]
    rs, guids = [], set()
    args_of = {}
    try:
        for i, (w, p, lg, extra) in enumerate((
                (other, other_pool, logs[1][1], ['--kill-at', 'step:clone']),
                (work, pool, logs[0][1], ['--kill-at', 'record:begun']),
                (work, pool, logs[0][1], []))):
            args = node.args(cmd, name, p, t, alt, w) + ['--log', lg] + extra
            args_of[i] = args
            label = f'{key}.{i + 1}'
            rc.drive(node.cdir, label, [], args)
            r = rc.run_files(node.cdir, label)
            rs.append(r)
            guids |= {g for _s, g in records(r['out'])}
            if i == 0:
                # The other's serve ends, as a serve that was stopped.
                for pid in serves_of(procs(), works)[other]:
                    try:
                        os.kill(pid, signal.SIGTERM)
                    except OSError:
                        pass
                end = time.monotonic() + 60
                while time.monotonic() < end and serves_of(procs(), works)[other]:
                    time.sleep(0.25)
                if serves_of(procs(), works)[other]:
                    raise rc.RigError(f'{key}: the other\'s serve outlived SIGTERM')
        inv = inventory(rc, alt, works, logs[0][1])
        deleted = delete_clone_by_hand(rc, node, args_of[2])
        pools = {nm: g for nm, g in inv['pools'].items() if g in guids}
        k = judge_leak_other(rs, deleted, pools)
        if k:
            return key, 'FAILED', '; '.join(k)[:800]
        return key, 'ok', ('3 runs: the other work directory\'s clone, served, was not deleted by the undo of a '
                           'run killed at record:begun nor by its own failure\'s; its delete found it')
    finally:
        bad = []
        for w, p, lb in ((work, pool, key), (other, other_pool, name)):
            bad += rc.clean(p, w, node.cdir, lb)
        bad += sweep(rc, guids, works)
        for img, loop in logs:
            code, _o, err = rc.run(['losetup', '-d', loop], 60)
            if code:
                bad.append(f'losetup -d {loop}: exit {code}: {rc.flat(err)[-120:]}')
            if os.path.exists(img):
                os.unlink(img)
        if bad:
            raise rc.RigError(f'cleaning up {key} failed: {"; ".join(bad)}')


def judge_new_guid(g1, g2, n):
    """What run N did wrong as to the pool's GUID: [] when it has one of
    its own (G2), not the killed run's G1; a run with no GUID is left to
    first_restore's record lines."""
    return [f'run {n} has the killed run\'s GUID {g1}'] if g2 is not None and g2 == g1 else []


def judge_record_removed(r):
    """What the run after an undo killed at undo:record did wrong: [] when
    it found no record (that undo had removed it)."""
    return ['it found a record that the undo before it had removed'] if undo_lines(r['out'])[0] is not None else []


def judge_course(rc, f, t, course, pool, work, rs, invs, seen):
    """(verdict, detail) of a course from its runs RS, the inventory after
    each (INVS) and what the last left (SEEN)."""
    key, kind, cmd, point, _runs = course
    bad, g1 = judge_killed(rs[0], cmd, 'step:log' if kind in ('undo', 'skipped') else point)
    bad = [f'run 1: {b}' for b in bad]
    first_point = 'step:log' if kind in ('undo', 'skipped') else point
    state = state_at(cmd, first_point)
    if kind in ('kill', 'leak_same'):
        bad += [f'run 2: {b}' for b in judge_undo(rs[1], cmd, point, state)]
    elif kind == 'done':
        bad += [f'run 2: {b}' for b in judge_refused(rs[1], cmd, t, pool, invs[0], invs[1])]
        bad += [f'run 3: {b}' for b in judge_undo(rs[2], cmd, point, state)]
    elif kind == 'undo':
        step = point.split(':', 1)[1]
        b2, _g = judge_killed(rs[1], cmd, point)
        bad += [f'run 2: {b}' for b in b2]
        bad += [f'run 2: {b}' for b in judge_undo(rs[1], cmd, first_point, state, killed_at=step)]
        if step == 'record':
            bad += [f'run 3: {x}' for x in judge_record_removed(rs[2])]
        else:
            done = UNDO_STEPS[:UNDO_STEPS.index(step) + 1]
            bad += [f'run 3: {b}' for b in judge_undo(rs[2], cmd, first_point, state, done_steps=done)]
    last = rs[-1]
    pool_now = pool if kind != 'skipped' else pool + 'b'
    b, g2 = first_restore(rc, f, last, cmd, pool_now, seen['alt'] if seen else '', seen)
    bad += [f'run {len(rs)}: {x}' for x in b]
    bad += judge_new_guid(g1, g2, len(rs))
    left = judge_left(invs[-1], cmd, pool_now, g1, g2, work if kind != 'skipped' else work + '-2')
    if kind == 'skipped':
        if bad:
            return 'ERROR', 'not made: ' + '; '.join(bad)[:600]
        return ('CAUGHT', 'left after an undo skipped: ' + '; '.join(left)[:400]) if left else \
            ('FAILED', f'not caught: nothing of run 1 (GUID {g1}) found after a run in a fresh work directory')
    bad += [f'left: {x}' for x in left]
    if bad:
        return 'FAILED', '; '.join(bad)[:800]
    did = 'restored' if cmd == 'restore' else 'browsed'
    return 'ok', f'{len(rs)} runs: killed at {point}; ' + {
        'kill': f'run 2 undid the {state} record and {did}',
        'leak_same': f'run 2 undid the {state} record, left the leaked clone alone and {did} on it',
        'done': f'run 2 refused the done record and changed nothing; run 3 (--undo-done) undid it and {did}',
        'undo': f'run 3 finished the undo and {did}'}[kind] + f'; GUID {g1} gone, {g2} in place'
