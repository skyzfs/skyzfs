#!/usr/bin/env python3
"""M3.9's pilot: the status poller and the figures (calibration only).

    python3 -I tests/kernel/m39_pilot.py poll --skyzfsd BIN --dir VOL --run-dir RUN
        --out FILE --every S --stop FILE [--image FILE] [--df DIR]
    python3 -I tests/kernel/m39_pilot.py figures OUT [--summary FILE]
    python3 -I tests/kernel/m39_pilot.py judge OUT --course NAME [--summary FILE]

`poll` runs `skyzfsd status` every S seconds until the file --stop is
there, and writes one JSON line a look: `ms` (wall clock, ms), `s` (the
status's `key value` lines, the value as printed) or `err`, and where
asked `img` (the image's allocated bytes, st_blocks x 512) and `free`
(the free bytes of the file system that holds --df, for an unprivileged
user as df shows them).

`figures` reads what tests/kernel/m39-pilot.sh left in OUT and writes
OUT/figures.tsv (figure, value, unit, how it was measured) and a
Markdown table. The pilot's figures judge nothing: every line is a
measurement, `NOT REACHED` (with the reason) where the pilot did not get
to it, or `ERROR` where the rig failed on the way.

The exit courses are judged, each by its own module beside this one,
m39_course_NAME.py (loaded by its file name, so a course added in
another branch touches nothing here). A module has COURSE, TITLE, COLS
(the table's columns, `run` first and `verdict` last) and runs(OUT), one
dict a run with those keys and `notes`. A verdict begins with PASS,
INFO, FAILED (a verdict against the daemon) or ERROR (the rig's own).
`judge` writes the course's table and ends 1 where a run FAILED, else 2
where a run is ERROR, no run was found, or a phase of the course failed
(OUT/phase-errors.tsv), else 0. `figures` adds every course's table.
"""
import argparse
import importlib.util
import json
import os
import re
import subprocess
import sys
import time

MIB = 1 << 20
GIB = 1 << 30


# ---------------------------------------------------------------- poll

def parse_status(text):
    """`key value` lines into a dict (the value as printed, stripped)."""
    out = {}
    for line in text.splitlines():
        k, _, v = line.partition(' ')
        if re.fullmatch(r'[a-z][a-z0-9_]*', k):
            out.setdefault(k, v.strip())
    return out


def poll(a):
    with open(a.out, 'a', encoding='utf-8') as f:
        while not os.path.exists(a.stop):
            row = {'ms': int(time.time() * 1000)}
            try:
                p = subprocess.run([a.skyzfsd, 'status', '--dir', a.dir, '--run-dir', a.run_dir],
                                   capture_output=True, text=True, timeout=20, check=False)
                if p.returncode == 0:
                    row['s'] = parse_status(p.stdout)
                else:
                    row['err'] = f'rc {p.returncode}: {p.stderr.strip()[-200:]}'
            except (OSError, subprocess.SubprocessError) as e:
                row['err'] = str(e)[-200:]
            if a.image:
                try:
                    row['img'] = os.stat(a.image).st_blocks * 512
                except OSError:
                    pass
            if a.df:
                try:
                    v = os.statvfs(a.df)
                    row['free'] = v.f_bavail * v.f_frsize
                except OSError:
                    pass
            f.write(json.dumps(row, sort_keys=True) + '\n')
            f.flush()
            end = time.time() + a.every
            while time.time() < end and not os.path.exists(a.stop):
                time.sleep(0.1)


# ------------------------------------------------------------- reading

def read_lines(path):
    try:
        with open(path, encoding='utf-8', errors='replace') as f:
            return f.read().splitlines()
    except OSError:
        return None


def read_tsv(path):
    """KEY<TAB>VALUE lines into a dict (the last of a key wins)."""
    out = {}
    for line in read_lines(path) or []:
        k, sep, v = line.partition('\t')
        if sep:
            out[k] = v
    return out


def read_polls(path):
    rows = []
    for line in read_lines(path) or []:
        try:
            rows.append(json.loads(line))
        except ValueError:
            continue
    return rows


def num(v):
    try:
        return int(v)
    except (TypeError, ValueError):
        return None


def last_num(polls, key):
    for r in reversed(polls):
        v = num(r.get('s', {}).get(key))
        if v is not None:
            return v
    return None


def max_num(polls, key):
    vals = [num(r.get('s', {}).get(key)) for r in polls]
    vals = [v for v in vals if v is not None]
    return max(vals) if vals else None


def fmt(v, nd=1):
    if v is None:
        return 'n/a'
    if isinstance(v, float):
        return f'{v:.{nd}f}'
    return str(v)


def pgbench(path):
    """tps (the summary's, without the initial connection), the
    progress lines (t, tps), failed transactions, and whether it ended
    with an error line."""
    lines = read_lines(path)
    if lines is None:
        return None
    tps = None
    prog = []
    failed = None
    errors = []
    for ln in lines:
        m = re.match(r'tps = ([0-9.]+) \(without initial connection time\)', ln)
        if m:
            tps = float(m.group(1))
        m = re.match(r'progress: ([0-9.]+) s, ([0-9.]+) tps', ln)
        if m:
            prog.append((float(m.group(1)), float(m.group(2))))
        m = re.match(r'number of failed transactions: ([0-9]+)', ln)
        if m:
            failed = int(m.group(1))
        if re.search(r'(?i)\berror\b|FATAL|could not|aborted', ln):
            errors.append(ln.strip())
    return {'tps': tps, 'progress': prog, 'failed': failed, 'errors': errors}


# -------------------------------------------------------------- figures

def fig_machine(out):
    rows = []
    facts = read_lines(os.path.join(out, 'facts.txt'))
    if facts is None:
        return [('1 machine', 'ERROR', '', 'no facts.txt')]
    kv = {}
    dfs = []
    params = {}
    for ln in facts:
        w = ln.split()
        if not w:
            continue
        if w[0] == 'df' and len(w) >= 4:
            dfs.append((w[1], num(w[2]), num(w[3]), w[4] if len(w) > 4 else ''))
        elif w[0] == 'zfs_param' and len(w) >= 3:
            params[w[1]] = num(w[2])
        else:
            kv[w[0].rstrip(':')] = ' '.join(w[1:])
    rows.append(('1 vCPU', kv.get('nproc', 'n/a'), 'CPUs', '`nproc`'))
    mem = num(kv.get('MemTotal'))
    rows.append(('1 RAM', fmt(mem / GIB, 2) if mem else 'n/a', 'GiB', '/proc/meminfo MemTotal (`free -b` in free.txt)'))
    for target, size, avail, what in dfs:
        rows.append((f'1 free on {target} ({what})', fmt(avail / GIB, 1) if avail is not None else 'n/a', 'GiB',
                     f'`df -B1` avail, of {fmt(size / GIB, 1) if size else "n/a"} GiB, before the pilot'))
    d = params.get('zfs_dirty_data_max')
    rows.append(('1 zfs_dirty_data_max (stock)', fmt(d / MIB, 0) if d else 'n/a', 'MiB',
                 '/sys/module/zfs/parameters, as loaded'))
    v = params.get('zfs_vdev_max_active')
    rows.append(('1 zfs_vdev_max_active', fmt(v), '', '/sys/module/zfs/parameters'))
    return rows


def busy_spans(polls):
    """The seconds the uploader was not idle, summed over the looks."""
    busy = 0.0
    for a, b in zip(polls, polls[1:]):
        st = a.get('s', {}).get('upload_state', '')
        if st and not st.startswith('idle') and not st.startswith('off'):
            busy += (b['ms'] - a['ms']) / 1000
    return busy


def fig_seed(out, prefix='m39'):
    d = os.path.join(out, f'{prefix}-seed')
    leg = read_tsv(os.path.join(d, 'leg.tsv'))
    polls = read_polls(os.path.join(d, 'polls.jsonl'))
    if not leg:
        return [('2 seed upload', 'NOT REACHED', '', 'no seed leg (see phase-errors.tsv)')]
    size = num(leg.get('size_bytes'))
    begin, done = num(leg.get('serve_ms')), num(leg.get('done_ms'))
    load_end = num(leg.get('load_end_ms'))
    blocks = last_num(polls, 'upload_blocks')
    zeros = last_num(polls, 'upload_zero_blocks')
    uploaded = last_num(polls, 'uploaded')
    busy = busy_spans(polls)
    how = (f"one serve with its uploads from its start; the pool made and loaded (pgbench -i -s "
           f"{leg.get('scale', '?')}), synced; done at the first status with uploaded >= 1, upload_state idle and "
           f"cuts_held 0; bytes = upload_blocks x 4096 over {fmt(uploaded)} cuts uploaded (zero blocks apart: "
           f"{fmt(zeros)})")
    if not done or not begin:
        return [('2 seed upload', 'NOT REACHED', '', 'no drained status within the limit: ' + how)]
    secs = (done - begin) / 1000
    data = (blocks or 0) * 4096
    rows = [('2 seed volume size', fmt(size / GIB, 0) if size else 'n/a', 'GiB', 'sparse, `skyzfsd create --size`'),
            ('2 seed data uploaded', fmt(data / MIB, 0), 'MiB', how),
            ('2 seed wall time', fmt(secs, 1), 's', 'serve start to drained (the load included)')]
    if load_end:
        rows.append(('2 seed lag after the load', fmt((done - load_end) / 1000, 1), 's',
                     'from the load\'s last sync to drained: what the uploader had left to do'))
    if busy > 0:
        rows.append(('2 seed upload speed (uploader busy)', fmt(data / MIB / busy, 1), 'MiB/s',
                     f'data uploaded / the {fmt(busy, 1)} s the status showed the uploader not idle (looks 1 s apart)'))
    rows.append(('2 seed upload speed (wall)', fmt(data / MIB / secs, 1) if secs > 0 else 'n/a', 'MiB/s',
                 'data uploaded / wall time'))
    mu = read_lines(os.path.join(d, 'minio-usage.txt'))
    if mu:
        rows.append(('2 MinIO after the seed', mu[-1], '', '`minio.sh usage`'))
    return rows


def fig_tpcb(out):
    d = os.path.join(out, 'm39-tpcb')
    pg = pgbench(os.path.join(d, 'tpcb.pgbench'))
    dev = read_tsv(os.path.join(d, 'dev.tsv'))
    if pg is None or not dev:
        return [('3 tpcb', 'NOT REACHED', '', 'no tpcb leg (see phase-errors.tsv)')]
    rows = [('3 tpcb tps', fmt(pg['tps'], 0), 'tps',
             f"pgbench tpcb-like -c {dev.get('clients')} -j {dev.get('jobs')} -T {dev.get('seconds')}, scale "
             f"{dev.get('scale')}, postgres in a cgroup of memory.max {dev.get('pg_mem')}, ARC max "
             f"{dev.get('arc_max_mib')} MiB, 0 ms origin, the source served complete with uploads; after 30 s warm-up")]
    t0, t1 = num(dev.get('t0_ms')), num(dev.get('t1_ms'))
    w0, w1 = num(dev.get('wsect0')), num(dev.get('wsect1'))
    r0, r1 = num(dev.get('rsect0')), num(dev.get('rsect1'))
    if None not in (t0, t1, w0, w1) and t1 > t0:
        s = (t1 - t0) / 1000
        rows.append(('3 tpcb write rate (device)', fmt((w1 - w0) * 512 / MIB / s, 1), 'MiB/s',
                     f"sectors written to {dev.get('dev')} (/sys/block/*/stat) over the {fmt(s, 0)} s run"))
        if None not in (r0, r1):
            rows.append(('3 tpcb read rate (device)', fmt((r1 - r0) * 512 / MIB / s, 1), 'MiB/s', 'the same, read'))
    return rows


def restore_steps(lines):
    steps = {}
    for ln in lines or []:
        w = ln.split()
        if len(w) == 4 and w[0] == 'step' and num(w[2]) is not None and num(w[3]) is not None:
            steps[w[1]] = (int(w[2]), int(w[3]))
    return steps


def fig_mount(out):
    rows = []
    legs = sorted(x for x in os.listdir(out) if re.fullmatch(r'm\d+[a-z]', x)) if os.path.isdir(out) else []
    if not legs:
        return [('7 mount time', 'NOT REACHED', '', 'no restore leg (see phase-errors.tsv)')]
    for leg_name in legs:
        d = os.path.join(out, leg_name)
        leg = read_tsv(os.path.join(d, 'leg.tsv'))
        steps = restore_steps(read_lines(os.path.join(d, 'restore.out')))
        st = parse_status('\n'.join(read_lines(os.path.join(d, 'status-after.txt')) or []))
        rc, wall = leg.get('rc'), num(leg.get('wall_ns'))
        if rc != '0' or wall is None:
            rows.append((f"7 mount {leg_name} ({leg.get('delay_ms', '?')} ms)", 'ERROR', '',
                         f"the restore ended {rc}: {leg.get('err', '')}"))
            continue
        split = ', '.join(f'{k} {fmt((e - b) / 1e9, 2)}' for k, (b, e) in steps.items())
        first = min((b for b, _ in steps.values()), default=None)
        last = max((e for _, e in steps.values()), default=None)
        span = fmt((last - first) / 1e9, 2) if first is not None else 'n/a'
        rows.append((f"7 mount {leg_name} ({leg.get('delay_ms')} ms origin, {leg.get('size_gib')} GiB)",
                     fmt(wall / 1e9, 2), 's',
                     f"`skyzfs-agent restore` (no --hydrate) wall clock, cold: new clone, page cache dropped; steps "
                     f"(s): {split}; first step start to mount end {span} s; the clone's status after: cache_fetches "
                     f"{st.get('cache_fetches', 'n/a')}, cache_filled {st.get('cache_filled', 'n/a')}, "
                     f"cache_fetching_bytes_max {st.get('cache_fetching_bytes_max', 'n/a')}"))
    return rows


def hydrate_rate(polls):
    """MiB/s of blocks made local while the walk ran, the block size
    taken as the volume's bytes over cache_hydrate_total."""
    run = [r for r in polls if r.get('s', {}).get('cache_hydrate', '').startswith(('running', 'held', 'waiting',
                                                                                     'promoted'))]
    if len(run) < 2:
        return None, None
    a, b = run[0], run[-1]
    ha, hb = num(a['s'].get('cache_hydrated')), num(b['s'].get('cache_hydrated'))
    fa, fb = num(a['s'].get('cache_hydrate_fetched')), num(b['s'].get('cache_hydrate_fetched'))
    secs = (b['ms'] - a['ms']) / 1000
    if ha is None or hb is None or secs <= 0:
        return None, None
    local = (hb - ha) * 4096 / MIB / secs
    fetched = ((fb - fa) * 4096 / MIB / secs) if None not in (fa, fb) else None
    return local, fetched


def du_kind(alloc, apparent, local, promoted):
    """Whether the image is written whole or kept sparse: its allocated
    bytes against its size (promoted) or against the bytes local so far
    (a walk that ended before)."""
    if alloc is None or not apparent:
        return 'n/a'
    base = apparent if promoted else local
    if not base:
        return 'n/a'
    r = alloc / base
    if r >= 0.9:
        return f'physically written ({r:.2f} of the {"size" if promoted else "blocks local"})'
    return f'sparse ({r:.2f} of the {"size" if promoted else "blocks local"})'


def fig_hydrate(out):
    rows = []
    for label, what in (('hyd32', '--hydrate (rate not given: 32 MiB/s)'), ('hydmax', '--hydrate=4096 (asked)'),
                        ('hydf', '--hydrate=4096 (asked), the fallback volume')):
        d = os.path.join(out, label)
        leg = read_tsv(os.path.join(d, 'leg.tsv'))
        if not leg:
            if label != 'hydf':
                rows.append((f'4 hydration {label}', 'NOT REACHED', '', 'no such leg (see phase-errors.tsv)'))
            continue
        if leg.get('rc') != '0':
            rows.append((f'4 hydration {label}', 'ERROR', '', f"the restore ended {leg.get('rc')}: {leg.get('err', '')}"))
            continue
        polls = read_polls(os.path.join(d, 'polls.jsonl'))
        local, fetched = hydrate_rate(polls)
        total = last_num(polls, 'cache_hydrate_total')
        hyd = last_num(polls, 'cache_hydrated')
        end = leg.get('end', '?')
        rows.append((f"4 hydration walk {label} ({leg.get('delay_ms')} ms, {leg.get('size_gib')} GiB)",
                     fmt(local, 1), 'MiB/s',
                     f"{what}: cache_hydrated's growth x 4096 over the walk's looks (fetched from the store: "
                     f"{fmt(fetched, 1)} MiB/s); ended: {end} after {leg.get('waited_s', '?')} s at "
                     f"{fmt(hyd)} of {fmt(total)} blocks"))
        du = read_tsv(os.path.join(d, 'du.tsv'))
        if du:
            alloc, app = num(du.get('du_bytes')), num(du.get('apparent_bytes'))
            data = num(du.get('pool_alloc_bytes'))
            local_b = hyd * 4096 if hyd is not None else None
            rows.append((f"5 du of the image after {label} ({'promoted' if end == 'promoted' else end})",
                         fmt(alloc / GIB, 2) if alloc is not None else 'n/a', 'GiB',
                         f"`du -B1` of home.img; apparent {fmt(app / GIB if app else None, 1)} GiB; the pool "
                         f"allocates {fmt(data / GIB if data else None, 2)} GiB; blocks local "
                         f"{fmt(local_b / GIB if local_b else None, 2)} GiB: "
                         f"{du_kind(alloc, app, local_b, end == 'promoted')}"))
    return rows


def pool_problem(leg):
    """What is wrong with the pool as leg.tsv's pool_* lines (pool_facts
    in m39-pilot.sh) say, or None: it is ONLINE, `zpool status -x` says
    healthy, no data errors, and a scrub that ran repaired nothing and
    found no error."""
    health = leg.get('pool_health', '')
    if health != 'ONLINE':
        return f"the pool is {health or 'not read'}"
    state = leg.get('pool_state', '')
    if 'is healthy' not in state:
        return f"zpool status -x: {state or 'not read'}"
    errs = leg.get('pool_errors', '')
    if errs != 'errors: No known data errors':
        return errs or 'no errors line in zpool status'
    scan = leg.get('pool_scan', '')
    if 'scrub' in scan and not re.search(r'scrub repaired 0B? .*with 0 errors', scan):
        return f'scrub: {scan}'
    return None


def outage_short(leg, least_s=600):
    """The rig's own error where the store was not down least_s seconds
    (down_ms to up_ms), or None."""
    down, up = num(leg.get('down_ms')), num(leg.get('up_ms'))
    if down is None or up is None:
        return 'the outage was not recorded'
    if up - down < least_s * 1000:
        return f'the store was down {(up - down) / 1000:.0f} s, under {least_s}'
    return None


def disk_short(leg):
    """The rig's own error where the free bytes under WORK at the leg's
    end (free_end, read by leg_end in m39-pilot.sh) were under the guard
    (guard_bytes, M39_GUARD_GB): a full runner disk is never charged to
    the daemon. None where they were not, or were not recorded."""
    free, guard = num(leg.get('free_end')), num(leg.get('guard_bytes'))
    if free is None or guard is None or free >= guard:
        return None
    return f'the runner disk had {free / GIB:.1f} GiB free at the leg\'s end, under the guard of {guard / GIB:.0f} GiB'


def verdict_words(errors, failures, passed='PASS'):
    """ERROR before FAILED before passed; the reasons after the word."""
    if errors:
        return 'ERROR ' + '; '.join(errors)
    if failures:
        return 'FAILED ' + '; '.join(failures)
    return passed


# ------------------------------------------------------------- courses

def course_modules():
    """{NAME: module} of every m39_course_NAME.py beside this file."""
    here = os.path.dirname(os.path.abspath(__file__))
    mods = {}
    for f in sorted(os.listdir(here)):
        m = re.fullmatch(r'm39_course_([a-z0-9]+)\.py', f)
        if not m:
            continue
        spec = importlib.util.spec_from_file_location(f[:-3], os.path.join(here, f))
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        mods[m.group(1)] = mod
    return mods


def course_table(mod, runs):
    cols = mod.COLS
    md = ['', f'### {mod.TITLE}', '', '| ' + ' | '.join(cols) + ' |', '|' + '---|' * len(cols)]
    md += ['| ' + ' | '.join(str(r.get(c, 'n/a')).replace('|', '/') for c in cols) + ' |' for r in runs]
    notes = [f"- {r['run']}: {r['notes']}" for r in runs if r.get('notes')]
    if notes:
        md += [''] + notes
    return md


def phase_errors(out, course=None):
    """phase-errors.tsv's lines, those of one course where named (its
    phase and its legs, NAME and NAME-...)."""
    lines = [ln for ln in read_lines(os.path.join(out, 'phase-errors.tsv')) or [] if ln.strip()]
    if course is None:
        return lines
    keep = []
    for ln in lines:
        ph = ln.split('\t', 1)[0]
        if ph == course or ph.startswith(course + '-') or ph.startswith('seed') or ph == 'setup':
            keep.append(ln)
    return keep


def judge_code(verdicts, errs):
    if any(v.startswith('FAILED') for v in verdicts):
        return 1
    if errs or not verdicts or any(v.startswith('ERROR') for v in verdicts):
        return 2
    return 0


def judge(a):
    mods = course_modules()
    mod = mods.get(a.course)
    if mod is None:
        sys.stderr.write(f"no course {a.course} (m39_course_{a.course}.py); there are: {' '.join(mods)}\n")
        return 64
    runs = mod.runs(a.out)
    errs = phase_errors(a.out, a.course)
    verdicts = [r['verdict'] for r in runs]
    code = judge_code(verdicts, errs)
    md = [f'## M3.9 exit course {a.course}: {mod.TITLE}', '']
    md += [ln for r in fig_machine(a.out) for ln in [f'- {r[0]}: {r[1]} {r[2]} ({r[3]})']]
    md += course_table(mod, runs) if runs else ['', 'No run of the course was recorded.']
    if errs:
        md += ['', 'Phases that failed (the rig\'s own error):', ''] + [f'- `{e}`' for e in errs]
    md += ['', f"**Exit {code}**: {('a run FAILED (a verdict against the daemon)', 'a run is ERROR or the rig failed (not a verdict)')[code - 1] if code else 'every run PASS or INFO'}."]
    text = '\n'.join(md) + '\n'
    if a.summary:
        with open(a.summary, 'a', encoding='utf-8') as f:
            f.write(text)
    sys.stdout.write(text)
    return code


def fig_ahead(out):
    lines = read_lines(os.path.join(out, 'ahead-dropped.txt')) or []
    in_status = any(ln.startswith('status.rs ') and 'none' not in ln for ln in lines)
    seen = False
    for root, _dirs, files in os.walk(out):
        for f in files:
            if f.endswith('.jsonl'):
                for r in read_polls(os.path.join(root, f)):
                    if 'ahead_dropped' in r.get('s', {}):
                        seen = True
                        break
    where = '; '.join(ln for ln in lines if ln and not ln.startswith('status.rs none'))[:600]
    return [('8 ahead_dropped in status v28', 'yes' if (in_status or seen) else 'no', '',
             f"grep of the status writer (crates/skyzfs-ublk/src/status.rs) and of every status the pilot read "
             f"({'seen' if seen else 'never seen'}); the key is in: {where or 'nothing'}")]


def figures(a):
    out = a.out
    rows = []
    for f in (fig_machine, fig_seed, fig_tpcb, fig_hydrate, fig_mount, fig_ahead):
        try:
            rows += f(out)
        except Exception as e:  # noqa: BLE001 - one figure's failure must not lose the others
            rows.append((f.__name__, 'ERROR', '', f'the figures script failed: {e!r}'))
    errs = read_lines(os.path.join(out, 'phase-errors.tsv')) or []
    with open(os.path.join(out, 'figures.tsv'), 'w', encoding='utf-8') as f:
        for r in rows:
            f.write('\t'.join(str(x).replace('\t', ' ') for x in r) + '\n')
    md = ['## M3.9 pilot: calibration figures', '',
          '| figure | value | unit | how |', '|---|---|---|---|']
    for r in rows:
        md.append('| ' + ' | '.join(str(x).replace('|', '/') for x in r) + ' |')
    for name, mod in course_modules().items():
        try:
            runs = mod.runs(out)
        except Exception as e:  # noqa: BLE001 - one course's failure must not lose the rest
            md += ['', f'Course {name}: the judge failed: {e!r}']
            continue
        if runs:
            md += course_table(mod, runs)
    if errs:
        md += ['', 'Phases that failed (the rig\'s own error, not a verdict):', '']
        md += [f'- `{e}`' for e in errs if e.strip()]
    text = '\n'.join(md) + '\n'
    if a.summary:
        with open(a.summary, 'a', encoding='utf-8') as f:
            f.write(text)
    sys.stdout.write(text)
    return 0


def main(argv=None):
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest='cmd', required=True)
    q = sub.add_parser('poll')
    q.add_argument('--skyzfsd', required=True)
    q.add_argument('--dir', required=True)
    q.add_argument('--run-dir', required=True)
    q.add_argument('--out', required=True)
    q.add_argument('--every', type=float, default=2.0)
    q.add_argument('--stop', required=True)
    q.add_argument('--image')
    q.add_argument('--df')
    g = sub.add_parser('figures')
    g.add_argument('out')
    g.add_argument('--summary')
    j = sub.add_parser('judge')
    j.add_argument('out')
    j.add_argument('--course', required=True)
    j.add_argument('--summary')
    a = p.parse_args(argv)
    if a.cmd == 'poll':
        poll(a)
        return 0
    if a.cmd == 'judge':
        return judge(a)
    return figures(a)


if __name__ == '__main__':
    sys.exit(main())
