"""Plants of the next look at #191, at 8cd4fca (the plants of the review
at 339c64f, with the C1 test's new anchors): the check before the send in
`Agent::ask` taken out or bent (C1*), the report `not-sent` left out or
bent (R*), and the C1 test's own rows bent (T*). Each is applied alone,
as text, to a clean worktree of the head; the agent's library tests run
with a 900 s limit; then the files are restored (try/finally).

  KILLED       a suite failed (a test caught the plant)
  SURVIVED     every suite passed
  NOT APPLIED  the text to replace was not found exactly once
  TIMEOUT      a suite ran past 900 s (counted as caught, and said)

For the C1 test the failing rows are counted by save (ms) and by course
(the step, and whether the row is kept).

WORKTREE=<path> CARGO_TARGET_DIR=<path> python3 -I plants191b.py [ids...]
DRY=1 only checks that every plant applies.
"""
import collections, os, re, subprocess, sys, time

W = os.environ["WORKTREE"]
EN = "crates/skyzfs-agent/src/engine.rs"
TE = "crates/skyzfs-agent/src/engine/tests.rs"

LIB = ["cargo", "test", "-p", "skyzfs-agent", "--lib"]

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
WALL = (EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                               "self.clock.now_ms().saturating_sub(sent)"))
STEPS = "        let mut steps = vec![0, 7_200_000];\n"
BACK = "            steps.push(back);\n"
KEPT = "            for kept in [false, true] {\n"
WANT = "        want += steps.len() * (24 + 12);\n"
ROWS = "    assert_eq!(rows, (2 + 3 * 6) * (24 + 12));\n"
SKEW = "        skew_ms: None,\n"
MADE = "        .any(|(n, o)| *n == t && matches!(o, Outcome::Published(_)));\n"
HOLD_NOW = "                asked_ms.saturating_add(self.clock.mono_ms().saturating_sub(mono))\n"
HOLD_WALL = (EN, HOLD_NOW, "                wall.max(mono.min(0))\n")


def late(ms):
    return (EN, IF, IF.replace("> ms(plan::ASKING_SLACK)", f"> ms(plan::ASKING_SLACK) + {ms}"))


def told(expr):
    return (EN, TELL, TELL.replace("NotSent(took)", f"NotSent({expr})"))


P = [
    ("C1a", "no check before the send", [(EN, CHECK, "")]),
    ("C1b", "the slack left out of the asking deadline",
     [(EN, DEADLINE, "            sent.saturating_add(ms(skyzfs_control::ASK_LIMIT)),\n")]),
    ("C1c", "the check against twice the slack (too wide)",
     [(EN, IF, IF.replace("> ms(plan::ASKING_SLACK)", "> 2 * ms(plan::ASKING_SLACK)"))]),
    ("C1c2", "the check 1 s late", [late(1000)]),
    ("C1c3", "the check 500 ms late", [late(500)]),
    ("C1c4", "the check 999 ms late", [late(999)]),
    ("C1c5", "the check 1 ms late", [late(1)]),
    ("C1d", "the boundary moved: nothing sent at exactly the slack (>=)",
     [(EN, IF, IF.replace("took > ms(", "took >= ms("))]),
    ("C1d2", "the check at half the slack (too narrow)",
     [(EN, IF, IF.replace("> ms(plan::ASKING_SLACK)", "> ms(plan::ASKING_SLACK) / 2"))]),
    ("C1d3", "the check 1 ms early (too narrow by 1 ms)",
     [(EN, IF, IF.replace("> ms(plan::ASKING_SLACK)", "> ms(plan::ASKING_SLACK) - 1"))]),
    ("C1e", "the check on the wall clock, from the record's `sent` (the look's C1e)", [WALL]),
    ("C1e2", "the wall clock with the sign reversed (sent - now)",
     [(EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                              "sent.saturating_sub(self.clock.now_ms())"))]),
    ("C1e3", "the larger of the two clocks' times",
     [(EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                              "self.clock.mono_ms().saturating_sub(sent_mono).max(self.clock.now_ms().saturating_sub(sent))"))]),
    ("C1e4", "the smaller of the two clocks' times",
     [(EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                              "self.clock.mono_ms().saturating_sub(sent_mono).min(self.clock.now_ms().saturating_sub(sent))"))]),
    ("C1f", "the steady clock read after the asking save",
     [(EN, STAMP, STAMP.replace("        let sent_mono = self.clock.mono_ms();\n", "")),
      (EN, AT_ASKING, "        let sent_mono = self.clock.mono_ms();\n" + AT_ASKING)]),
    ("C1g", "the check moved before the point `Ask` (a stop at that point not counted)",
     [(EN, CHECK, ""),
      (EN, AT_ASKING, AT_ASKING.replace("        self.point(Effect::Ask, false)?;\n",
                                        CHECK + "        self.point(Effect::Ask, false)?;\n"))]),
    ("C1h", "the operands of the check swapped (never past the slack)",
     [(EN, TOOK, TOOK.replace("self.clock.mono_ms().saturating_sub(sent_mono)",
                              "sent_mono.saturating_sub(self.clock.mono_ms())"))]),
    ("R1", "the skip not told", [(EN, TELL, "")]),
    ("R2", "told, but the request sent all the same", [(EN, TELL + RET, TELL + "        }\n")]),
    ("R3", "told at every ask, sent or not",
     [(EN, IF, "        self.tell(&name, Report::NotSent(took));\n" + IF)]),
    ("R4", "told as NotSent(0)", [told("0")]),
    ("R5", "told with the wall clock's time, the check on the steady clock",
     [(EN, TELL, "            let wall = self.clock.now_ms().saturating_sub(sent);\n"
       + TELL.replace("NotSent(took)", "NotSent(wall)"))]),
    ("R6", "told once a process for each publish, whatever its value",
     [(EN, TELL, "            if !self.reports.iter().any(|(n, r)| *n == name && matches!(r, Report::NotSent(_))) {\n"
       + "    " + TELL + "            }\n")]),
    ("R7", "told with the time past the slack, not the time since the record's",
     [told("took - ms(plan::ASKING_SLACK)")]),
    ("R8", "told rounded down to the second", [told("took / 1000 * 1000")]),
    ("R9", "told at every skip, an exact repeat of the value too (no de-duplication)",
     [(EN, TELL, "            if let Some(sink) = &mut self.sink {\n"
       "                sink(&name, &Report::NotSent(took));\n            }\n"
       "            self.reports.push((name.clone(), Report::NotSent(took)));\n")]),
    ("T1", "the C1 test's step-back course stepped forward instead (head code)",
     [(TE, BACK, BACK.replace("push(back)", "push(-back)"))]),
    ("T1e", "the step-back course stepped forward instead, with C1e",
     [(TE, BACK, BACK.replace("push(back)", "push(-back)")), WALL]),
    ("T2e", "no two-hour course, with C1e",
     [(TE, STEPS, STEPS.replace("vec![0, 7_200_000]", "vec![0]")),
      (TE, ROWS, ROWS.replace("(2 + 3 * 6)", "(1 + 2 * 6)")), WALL]),
    ("T3e", "only the kept rows, with C1e",
     [(TE, KEPT, KEPT.replace("[false, true]", "[true]")),
      (TE, WANT, WANT.replace("* (24 + 12)", "* 12")),
      (TE, ROWS, ROWS.replace("* (24 + 12)", "* 12")), WALL]),
    ("T4e", "the step undone at the lost answer (as at #189), with C1e",
     [(TE, SKEW, SKEW.replace("None", "Some(0)")), WALL]),
    ("H1", "the asking record's hold timed on the wall clock (`now_for` returns the wall clock)",
     [HOLD_WALL]),
    ("H1t", "H1, with the step undone at the lost answer (as at #189)",
     [HOLD_WALL, (TE, SKEW, SKEW.replace("None", "Some(0)"))]),
    ("TD", "the publish never counted made (the rows where T-d is checked)",
     [(TE, MADE, MADE.replace("Outcome::Published(_)))", "Outcome::Published(_)) && false)"))]),
]

C1_ROW = re.compile(r'"(Idle|Abandoned|Busy) no_answer=(\w+) give_up=(\w+) stuck=(\w+) slow=\[([\d, ]*)\] ms step=(-?\d+) ms kept=(\w+): (.*)')


def summarise(out):
    rows = collections.Counter()
    early = 0
    total = 0
    for l in out.splitlines():
        m = C1_ROW.search(l)
        if m:
            total += 1
            slow, step, kept = m.group(5), int(m.group(6)), m.group(7)
            course = ("back" if step < 0 else ("fwd2h" if step > 0 else "plain")) + ("/kept" if kept == "true" else "")
            rows[(int(slow.split(",")[0] or 0), course)] += 1
            if "released while pending true" in m.group(8):
                early += 1
    if not total:
        return ""
    by = ", ".join(f"{s}ms/{c}:{n}" for (s, c), n in sorted(rows.items()))
    return f" C1 rows failed {total} ({by}); released while pending in {early}"


def run(cmd):
    t = time.time()
    try:
        r = subprocess.run(cmd, cwd=W, capture_output=True, text=True, timeout=900)
    except subprocess.TimeoutExpired:
        return "TIMEOUT", time.time() - t, ""
    out = r.stdout + r.stderr
    failed = [l.split()[1] for l in out.splitlines() if l.startswith("test ") and l.rstrip().endswith("FAILED")]
    if r.returncode == 0:
        return "pass", time.time() - t, ""
    if "error[E" in out or "error: could not compile" in out:
        errs = sorted({l.strip() for l in out.splitlines() if l.startswith("error")})
        return "fail (does not build)", time.time() - t, " ".join(errs)[:300]
    return "fail", time.time() - t, " ".join(failed) + summarise(out)


want = sys.argv[1:]
for pid, what, edits in P:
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
    if os.environ.get("DRY"):
        print(f"{pid}: applies", flush=True)
        continue
    try:
        for f in files:
            open(os.path.join(W, f), "w").write(texts[f])
        verdict, secs, failed = run(LIB)
    finally:
        for f in files:
            open(os.path.join(W, f), "w").write(saved[f])
    v = "TIMEOUT (caught)" if verdict == "TIMEOUT" else ("SURVIVED" if verdict == "pass" else "KILLED")
    print(f"{pid} {what}: {v} [{verdict} {secs:.0f}s {failed}]".rstrip(), flush=True)
print("done", flush=True)
