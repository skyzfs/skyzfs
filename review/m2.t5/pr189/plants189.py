"""Plants of the review of #189 at fd1a89f: the check before the send in
`Agent::ask` taken out or bent (C1*), the new report `not-sent` left out
or bent (R*), the C1 test's own rows bent (T*), and #187's G1 (G*). Each
is applied alone, as text, to a clean worktree of the head; the agent's
library tests run with a 600 s limit (G*: `cargo build -p skyzfsd`,
without its tests, whose literals would fail on any new field); then the files are restored (try/finally).

  KILLED       a suite failed (a test caught the plant)
  SURVIVED     every suite passed
  NOT APPLIED  the text to replace was not found exactly once
  TIMEOUT      a suite ran past 600 s (counted as caught, and said)

For the C1 test the failing rows are counted, by slow and by course
(step, kept).

WORKTREE=<path> CARGO_TARGET_DIR=<path> python3 -I plants189.py [ids...]
"""
import collections, os, re, subprocess, sys, time

W = os.environ["WORKTREE"]
EN = "crates/skyzfs-agent/src/engine.rs"
TE = "crates/skyzfs-agent/src/engine/tests.rs"
SV = "bins/skyzfsd/src/serve.rs"
SR = "bins/skyzfsd/src/control/server.rs"

LIB = ["cargo", "test", "-p", "skyzfs-agent", "--lib"]
BUILD_D = ["cargo", "build", "-p", "skyzfsd"]

TOOK = "        let took = self.clock.mono_ms().saturating_sub(sent_mono);\n"
IF = "        if took > ms(plan::ASKING_SLACK) {\n"
TELL = "            self.tell(&name, Report::NotSent(took));\n"
RET = "            return Ok(Moved::No);\n        }\n"
CHECK = TOOK + IF + TELL + RET
DEADLINE = """            sent.saturating_add(ms(plan::ASKING_SLACK))
                .saturating_add(ms(skyzfs_control::ASK_LIMIT)),
"""
STAMP = """        let sent = self.clock.now_ms();
        let sent_mono = self.clock.mono_ms();
        let asking_until = plan::held_until(
"""
AT_ASKING = """        let memory = self.memory.entry(name.clone()).or_default();
        memory.accepted = Some((sent, sent_mono));
        memory.withdrawn = false;
        self.point(Effect::Ask, false)?;
"""
STEP_BACK = "            courses.push((-slow_ms, false));\n"
FIGS = """    let ChannelFigures {
        answered,
        peer,
        malformed,
        hung_up,
    } = figures;
"""
FIG_STRUCT = """    pub hung_up: u64,
}

#[derive(Default)]
struct Counts {
"""

P = [
    ("C1a", "no check before the send",
     [(EN, CHECK, "")], [LIB]),
    ("C1b", "the slack left out of the asking deadline",
     [(EN, DEADLINE, "            sent.saturating_add(ms(skyzfs_control::ASK_LIMIT)),\n")], [LIB]),
    ("C1c", "the check against twice the slack (too wide)",
     [(EN, IF, IF.replace("> ms(plan::ASKING_SLACK)", "> 2 * ms(plan::ASKING_SLACK)"))], [LIB]),
    ("C1c2", "the check one second late (too wide by 1 s)",
     [(EN, IF, IF.replace("> ms(plan::ASKING_SLACK)", "> ms(plan::ASKING_SLACK) + 1000"))], [LIB]),
    ("C1c3", "the check half a second late (too wide by 0.5 s)",
     [(EN, IF, IF.replace("> ms(plan::ASKING_SLACK)", "> ms(plan::ASKING_SLACK) + 500"))], [LIB]),
    ("C1c4", "the check 999 ms late",
     [(EN, IF, IF.replace("> ms(plan::ASKING_SLACK)", "> ms(plan::ASKING_SLACK) + 999"))], [LIB]),
    ("C1d", "the boundary moved: nothing sent at exactly the slack (>=)",
     [(EN, IF, IF.replace("took > ms(", "took >= ms("))], [LIB]),
    ("C1d2", "the check half the slack (too narrow)",
     [(EN, IF, IF.replace("> ms(plan::ASKING_SLACK)", "> ms(plan::ASKING_SLACK) / 2"))], [LIB]),
    ("C1e", "the check on the wall clock, from the record's `sent` (the look's C1e)",
     [(EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                              "self.clock.now_ms().saturating_sub(sent)"))], [LIB]),
    ("C1e2", "the wall clock with the sign reversed (sent - now)",
     [(EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                              "sent.saturating_sub(self.clock.now_ms())"))], [LIB]),
    ("C1e3", "the larger of the two clocks' times",
     [(EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                              "self.clock.mono_ms().saturating_sub(sent_mono).max(self.clock.now_ms().saturating_sub(sent))"))], [LIB]),
    ("C1e4", "the smaller of the two clocks' times",
     [(EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                              "self.clock.mono_ms().saturating_sub(sent_mono).min(self.clock.now_ms().saturating_sub(sent))"))], [LIB]),
    ("C1f", "the steady clock read after the asking save",
     [(EN, STAMP, STAMP.replace("        let sent_mono = self.clock.mono_ms();\n", "")),
      (EN, AT_ASKING, "        let sent_mono = self.clock.mono_ms();\n" + AT_ASKING)], [LIB]),
    ("C1g", "the check moved before the point `Ask` (a stop at that point not counted)",
     [(EN, CHECK, ""),
      (EN, AT_ASKING, AT_ASKING.replace("        self.point(Effect::Ask, false)?;\n",
                                        CHECK + "        self.point(Effect::Ask, false)?;\n"))], [LIB]),
    ("C1h", "the operands of the check swapped (never past the slack)",
     [(EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                              "sent_mono.saturating_sub(self.clock.mono_ms())"))], [LIB]),
    ("R1", "the skip not told",
     [(EN, TELL, "")], [LIB]),
    ("R2", "told, but the request sent all the same",
     [(EN, TELL + RET, TELL + "        }\n")], [LIB]),
    ("R3", "told at every ask, sent or not",
     [(EN, IF, "        self.tell(&name, Report::NotSent(took));\n" + IF)], [LIB]),
    ("R4", "told with a constant value (0): one line per publish in a process",
     [(EN, TELL, TELL.replace("NotSent(took)", "NotSent(0)"))], [LIB]),
    ("R5", "told with the wall clock's time, the check on the steady clock",
     [(EN, TELL, "            let wall = self.clock.now_ms().saturating_sub(sent);\n" + TELL.replace("NotSent(took)", "NotSent(wall)"))], [LIB]),
    ("T1", "the C1 test's step-back course stepped forward instead (head code)",
     [(TE, STEP_BACK, STEP_BACK.replace("-slow_ms", "slow_ms"))], [LIB]),
    ("T1e", "the C1 test's step-back course stepped forward instead, with C1e",
     [(TE, STEP_BACK, STEP_BACK.replace("-slow_ms", "slow_ms")),
      (EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                              "self.clock.now_ms().saturating_sub(sent)"))], [LIB]),
    ("T2e", "the C1 test without its two-hour course, with C1e",
     [(TE, "vec![(0, false), (7_200_000, false), (0, true)]", "vec![(0, false), (0, true)]"),
      (TE, "assert_eq!(rows, 6 * 24 * 3 + 5 * 24);", "assert_eq!(rows, 6 * 24 * 2 + 5 * 24);"),
      (EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                              "self.clock.now_ms().saturating_sub(sent)"))], [LIB]),
    ("G1a", "#187 G1: a fifth figure in ChannelFigures (must not build)",
     [(SR, FIG_STRUCT, FIG_STRUCT.replace("    pub hung_up: u64,\n}", "    pub hung_up: u64,\n    pub fifth: u64,\n}")),
      (SR, "            hung_up: self.hung_up.load(Ordering::Relaxed),\n",
       "            hung_up: self.hung_up.load(Ordering::Relaxed),\n            fifth: 0,\n")], [BUILD_D]),
    ("G1b", "#187 G1 as at the base: field access, with a fifth figure (builds: the gap)",
     [(SV, FIGS, ""),
      (SV, "        answered,\n        peer,\n        malformed,\n        hung_up: Some(hung_up),\n",
       "        answered: figures.answered,\n        peer: figures.peer,\n        malformed: figures.malformed,\n        hung_up: Some(figures.hung_up),\n"),
      (SR, FIG_STRUCT, FIG_STRUCT.replace("    pub hung_up: u64,\n}", "    pub hung_up: u64,\n    pub fifth: u64,\n}")),
      (SR, "            hung_up: self.hung_up.load(Ordering::Relaxed),\n",
       "            hung_up: self.hung_up.load(Ordering::Relaxed),\n            fifth: 0,\n")], [BUILD_D]),
]

C1_ROW = re.compile(r'"(Idle|Abandoned|Busy) no_answer=(\w+) give_up=(\w+) stuck=(\w+) slow=(\d+) s step=(-?\d+) ms kept=(\w+): (.*)')


def summarise(out):
    rows = collections.Counter()
    early = 0
    total = 0
    for l in out.splitlines():
        m = C1_ROW.search(l)
        if m:
            total += 1
            slow, step, kept = int(m.group(5)), int(m.group(6)), m.group(7)
            course = "kept" if kept == "true" else ("back" if step < 0 else ("fwd2h" if step > 0 else "plain"))
            rows[(slow, course)] += 1
            if "released while pending true" in m.group(8):
                early += 1
    if not total:
        return ""
    by = ", ".join(f"{s}s/{c}:{n}" for (s, c), n in sorted(rows.items()))
    return f" C1 rows failed {total} ({by}); released while pending in {early}"


def run(cmd):
    t = time.time()
    try:
        r = subprocess.run(cmd, cwd=W, capture_output=True, text=True, timeout=600)
    except subprocess.TimeoutExpired:
        return "TIMEOUT", time.time() - t, ""
    out = r.stdout + r.stderr
    failed = [l.split()[1] for l in out.splitlines() if l.startswith("test ") and l.rstrip().endswith("FAILED")]
    if r.returncode == 0:
        return "pass", time.time() - t, ""
    if "error[E" in out or "error: could not compile" in out:
        errs = sorted({l.strip() for l in out.splitlines() if l.startswith("error[E")})
        return "fail (does not build)", time.time() - t, " ".join(errs)[:300]
    return "fail", time.time() - t, " ".join(failed) + summarise(out)


want = sys.argv[1:]
for pid, what, edits, suites in P:
    if want and pid not in want:
        continue
    files = sorted({f for f, _, _ in edits})
    saved = {f: open(os.path.join(W, f)).read() for f in files}
    texts = dict(saved)
    bad = None
    for f, old, new in edits:
        n = texts[f].count(old)
        if n != 1:
            bad = f"NOT APPLIED ({f}: found {n})"
            break
        texts[f] = texts[f].replace(old, new)
    if bad:
        print(f"{pid} {what}: {bad}", flush=True)
        continue
    try:
        for f in files:
            open(os.path.join(W, f), "w").write(texts[f])
        results = []
        for cmd in suites:
            verdict, secs, failed = run(cmd)
            results.append(("LIB" if cmd is LIB else "BUILD", verdict, secs, failed))
    finally:
        for f in files:
            open(os.path.join(W, f), "w").write(saved[f])
    caught = any(v != "pass" for _, v, _, _ in results)
    timeout = any(v == "TIMEOUT" for _, v, _, _ in results)
    verdict = "TIMEOUT (caught)" if timeout else ("KILLED" if caught else "SURVIVED")
    detail = "; ".join(f"{n}: {v} {s:.0f}s {fl}".rstrip() for n, v, s, fl in results)
    print(f"{pid} {what}: {verdict} [{detail}]", flush=True)
