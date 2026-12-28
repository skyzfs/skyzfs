#!/usr/bin/env python3
"""Tests of clear_trigger_check.py: no kernel and no ZFS.
Run: python3 tests/kernel/test_clear_trigger_check.py"""
import os
import shutil
import subprocess
import tempfile
import unittest

import clear_trigger_check as c

HERE = os.path.dirname(os.path.abspath(__file__))
IDLE = "txg_sync threads' CPU time: 900 0 of 200 ticks; tasks waiting in zio_suspend: none"
STUCK = "txg_sync threads' CPU time: 900 198 of 200 ticks; tasks waiting in zio_suspend: z_null_int 880, spa_async 910"
GOOD = {"state_when_failing": "SUSPENDED", "spin_before_clear": IDLE, "device_back": "ok", "clear_rc": "0",
        "state_after_clear": "ONLINE", "write_after_clear": "ok", "destroyed": "ok"}
HUNG = {"state_when_failing": "SUSPENDED", "spin_before_clear": STUCK, "device_back": "ok", "clear_rc": "124",
        "spin_after_clear": STUCK, "state_after_clear": "SUSPENDED"}


def but(base, **change):
    f = {**base, **change}
    return {k: v for k, v in f.items() if v is not None}


class Word(unittest.TestCase):
    def is_(self, want, f):
        self.assertEqual(c.word(f)[0], want, f)

    def test_the_two_outcomes(self):
        self.is_("RESUMED", GOOD)
        self.is_("HANG", HUNG)

    def test_a_clear_that_ran_out_is_a_hang_only_with_both_signs(self):
        self.is_("OTHER", but(HUNG, spin_after_clear=IDLE))
        self.is_("OTHER", but(HUNG, spin_after_clear=STUCK.replace("198 of", "3 of")))
        self.is_("OTHER", but(HUNG, spin_after_clear=STUCK.replace("z_null_int 880, ", "")))
        self.is_("ERROR", but(HUNG, spin_after_clear=None))
        self.is_("ERROR", but(HUNG, spin_after_clear="txg_sync threads' CPU time: 900 not read; tasks waiting in zio_suspend: z_null_int 880"))

    def test_the_rigs_own_failures_are_not_trials(self):
        for f in (but(GOOD, error="zpool create: no"), but(HUNG, error="x"),
                  but(HUNG, state_when_failing="ONLINE"), but(HUNG, device_back="does not read"),
                  but(GOOD, clear_rc=None), but(GOOD, clear_rc=""), but(GOOD, spin_before_clear=None), {}):
            self.is_("ERROR", f)

    def test_a_clear_that_returned_and_did_not_help(self):
        for change in ({"state_after_clear": "SUSPENDED"}, {"write_after_clear": "failed"},
                       {"clear_rc": "1"}):
            self.is_("OTHER", but(GOOD, **change))

    def test_a_clear_not_run_or_not_looked_at_is_no_trial(self):
        for change in ({"clear_rc": "125"}, {"clear_rc": "127"}, {"state_after_clear": None}, {"write_after_clear": None},
                       {"state_after_clear": ""}, {"state_after_clear": "unknown"}, {"write_after_clear": ""}):
            self.is_("ERROR", but(GOOD, **change))

    def test_a_log_that_cannot_be_opened(self):
        """The command does not run, and its status says so and not "failed"."""
        script = """
eval "$(sed -n '/^logged()/,/^}/p' '%s/clear-trigger.sh')"
ran() { echo ran > "$1/mark"; return 3; }
logged "$1/log" ran "$1"; echo "$RC $(cat "$1/mark" 2>/dev/null)"
""" % HERE
        for is_dir, want in ((False, "3 ran"), (True, "125 ")):
            with tempfile.TemporaryDirectory() as t:
                if is_dir:
                    os.mkdir(os.path.join(t, "log"))
                out = subprocess.run(["bash", "-c", script, "x", t], capture_output=True, text=True, check=True).stdout
                self.assertEqual(out.rstrip("\n"), want)
        with open(os.path.join(HERE, "clear-trigger.sh"), encoding="utf-8") as f:
            text = f.read()
        self.assertEqual(text.count("logged \"$OUT/clear-$1.log\" lim $CLEAR_S zpool clear"), 1)
        self.assertEqual(text.count("zpool clear \"$pool\""), 1)

    def test_the_write_after_the_clear(self):
        """write_after of clear-trigger.sh with a lim that returns each status."""
        script = """
eval "$(sed -n '/^logged()/,/^}/p; /^write_after()/,/^}/p' '%s/clear-trigger.sh')"
DD=dd; lim() { return "$WANT"; }; rec() { printf '%%s\\t%%s\\n' "$1" "$2"; }
write_after /nowhere "$LOG"
""" % HERE
        for rc, log, want in ((0, "/dev/null", "RESUMED"), (1, "/dev/null", "OTHER"), (124, "/dev/null", "OTHER"),
                              (125, "/dev/null", "ERROR"), (126, "/dev/null", "ERROR"), (127, "/dev/null", "ERROR"),
                              (0, HERE, "ERROR"), (1, HERE, "ERROR")):
            line = subprocess.run(["bash", "-c", script], env={**os.environ, "WANT": str(rc), "LOG": log}, capture_output=True, text=True, check=True).stdout
            key, tab, value = line.rstrip("\n").partition("\t")
            self.assertTrue(tab, line)
            self.is_(want, {**but(GOOD, write_after_clear=None), key: value})

    def test_the_line_of_zfs_spin_say(self):
        """The line as zfs-stuck.sh writes it, over a made-up /proc."""
        with tempfile.TemporaryDirectory() as t:
            script = """
. '%(h)s/../lib/lim.sh'; . '%(h)s/klog.sh'; . '%(h)s/zfs-stuck.sh'
ZS_PROC=$1; ticks=$2
ticks_now() { echo "$1 ($2) $3 2 0 0 0 -1 0 0 0 0 0 $4 0 0 0 20 0 1 0 100 0 0" > "$ZS_PROC/$1/stat"; }
task() { mkdir -p "$ZS_PROC/$1"; echo "$2" > "$ZS_PROC/$1/comm"; ticks_now "$1" "$2" "$3" 0; echo "[<0>] $4+0x1/0x2 [zfs]" > "$ZS_PROC/$1/stack"; }
task 900 txg_sync R none; task 880 z_null_int D "$3"
zs_pause() { ticks_now 900 txg_sync R "$ticks"; echo later > "$ZS_PROC/now"; }
zs_now() { if [ -e "$ZS_PROC/now" ]; then echo 2000000; else echo 1000000; fi; }
zfs_spin_say
""" % {"h": HERE}
            for i, (ticks, fn, spin, held) in enumerate((("99", "zio_suspend", True, True), ("0", "zio_wait", False, False))):
                proc = os.path.join(t, str(i))
                os.mkdir(proc)
                line = subprocess.run(["bash", "-c", script, "x", proc, ticks, fn], capture_output=True, text=True, check=True).stdout.strip()
                self.assertEqual((c.spins(line), c.null_int_waits(line)), (spin, held), line)


BARE = """static __attribute__((noreturn)) void
txg_sync_thread(void *arg)
{
\tfor (;;) {
\t\t/*
\t\t * When we're suspended, nothing should be changing
\t\t */
\t\tif (spa_suspended(spa))
\t\t\tcontinue;
\t}
}
"""
FIX = BARE.replace("(spa))\n\t\t\tcontinue;", "(spa) && !tx->tx_exiting) {\n\t\t\ttxg_thread_wait(tx, &cpr, &tx->tx_sync_more_cv, hz);\n\t\t\tcontinue;\n\t\t}")


class Source(unittest.TestCase):
    def test_the_bare_continue_and_a_wait(self):
        self.assertEqual(c.source_word(BARE), "bare")
        self.assertEqual(c.source_word(BARE.replace("(spa))\n\t\t\tcontinue;", "(spa)) {\n\t\t\tcontinue;\n\t\t}")), "bare")
        self.assertEqual(c.source_word(FIX), "waits")

    def test_a_source_it_cannot_read_is_not_fixed(self):
        self.assertEqual(c.source_word(""), "unknown")
        self.assertEqual(c.source_word(BARE.replace("spa_suspended", "other")), "unknown")
        self.assertEqual(c.source_word(BARE.replace("txg_sync_thread", "txg_quiesce_thread")), "unknown")
        self.assertEqual(c.source_word(FIX.replace("txg_thread_wait", "dprintf")), "unknown")

    def test_the_fix_taken_out(self):
        self.assertEqual(c.undo(FIX), BARE)
        self.assertIsNone(c.undo(BARE))
        self.assertIsNone(c.undo(FIX.replace("txg_thread_wait", "dprintf")))


BUILT = {"build": "2.4.5", "ubuntu_module_srcversion": "AAA", "source_when_suspended": "waits", "built_module_srcversion": "BBB",
         "loaded_module_version": "2.4.5-1", "loaded_module_srcversion": "BBB"}
UBUNTU = {"build": "ubuntu", "ubuntu_module_srcversion": "AAA", "loaded_module_version": "2.4.1-1ubuntu5.1", "loaded_module_srcversion": "AAA"}


class Module(unittest.TestCase):
    def test_the_right_ones(self):
        self.assertEqual(c.module_fault(BUILT), "")
        self.assertEqual(c.module_fault(UBUNTU), "")
        self.assertEqual(c.module_fault(but(BUILT, build="2.4.4", loaded_module_version="2.4.4-1", source_when_suspended="bare")), "")
        self.assertEqual(c.module_fault(but(BUILT, build="2.4.5-unfixed", source_when_suspended="bare")), "")

    def test_the_wrong_ones(self):
        for f in (but(BUILT, loaded_module_version="2.4.1-1ubuntu5.1", loaded_module_srcversion="AAA"),
                  but(BUILT, loaded_module_srcversion="AAA"), but(BUILT, loaded_module_srcversion=None),
                  but(BUILT, built_module_srcversion="AAA", loaded_module_srcversion="AAA"),
                  but(BUILT, loaded_module_srcversion="CCC"), but(BUILT, build="2.4.5-unfixed"),
                  but(BUILT, source_when_suspended="bare"), but(BUILT, source_when_suspended="unknown"),
                  but(BUILT, source_when_suspended=None), but(BUILT, error="make failed"), but(BUILT, build="2.4.6"),
                  but(UBUNTU, loaded_module_srcversion="BBB"), but(UBUNTU, loaded_module_version="2.4.4-1ubuntu7")):
            self.assertNotEqual(c.module_fault(f), "", f)


class Jobs(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.root = d.name

    def put(self, build, n, trials, module=None, at=None, zed="inactive"):
        mod = module or (UBUNTU if build == "ubuntu" else BUILT)
        d = os.path.join(self.root, "%s-%d" % (build, n))
        os.mkdir(d)
        files = {"module": mod, "machine": {"kernel": "7.0", "zed": zed, "module_srcversion_at_trials": at or mod["loaded_module_srcversion"]}}
        files.update(("trial-%d" % (i + 1), f) for i, f in enumerate(trials))
        for name, f in files.items():
            with open(os.path.join(d, name + ".tsv"), "w", encoding="utf-8") as out:
                out.writelines("%s\t%s\n" % kv for kv in f.items())

    def judge(self, jobs=2, trials=2, builds=("ubuntu", "2.4.5")):
        status, lines = c.judge(self.root, jobs, trials, list(builds))
        return status, "\n".join(lines)

    def hung(self):
        self.put("ubuntu", 1, [HUNG])
        self.put("ubuntu", 2, [HUNG])

    def test_pass(self):
        self.hung()
        self.put("2.4.5", 1, [GOOD, GOOD])
        self.put("2.4.5", 2, [GOOD, GOOD])
        status, text = self.judge()
        self.assertEqual(status, 0, text)
        self.assertIn("| 2 of 2 | 2 of 2 | 2 of 2 | 0 | 0 |", text)
        self.assertIn("| 0 of 2 | 0 of 4 | 0 of 4 | 0 | 0 |", text)

    def test_a_hang_of_the_fixed_build(self):
        self.hung()
        self.put("2.4.5", 1, [GOOD, HUNG])
        self.put("2.4.5", 2, [GOOD, GOOD])
        status, text = self.judge()
        self.assertEqual(status, 1, text)
        self.assertIn("| 0 of 2 | 1 of 4 |", text)

    def test_another_failure_of_the_fixed_build(self):
        self.hung()
        self.put("2.4.5", 1, [GOOD, but(HUNG, spin_after_clear=IDLE)])
        self.put("2.4.5", 2, [GOOD, GOOD])
        self.assertEqual(self.judge()[0], 1)

    def test_no_hang_shows_nothing_without_a_trigger(self):
        self.put("ubuntu", 1, [GOOD, GOOD])
        self.put("ubuntu", 2, [HUNG])
        self.put("2.4.5", 1, [GOOD, GOOD])
        self.put("2.4.5", 2, [GOOD, GOOD])
        self.assertEqual(self.judge()[0], 1)
        self.assertEqual(self.judge(builds=["2.4.5"])[0], 1)

    def test_errors_and_missing_trials_are_no_verdict(self):
        self.hung()
        self.put("2.4.5", 1, [GOOD, GOOD])
        self.assertEqual(self.judge()[0], 2)  # job 2 is missing
        self.put("2.4.5", 2, [GOOD])
        self.assertEqual(self.judge()[0], 2)  # a trial is missing
        self.put("2.4.5", 3, [GOOD, but(GOOD, error="x")])
        self.put("ubuntu", 3, [HUNG])
        self.assertEqual(self.judge(jobs=3)[0], 2)

    def test_the_wrong_module_counts_for_nothing(self):
        self.hung()
        self.put("2.4.5", 1, [GOOD, GOOD])
        self.put("2.4.5", 2, [GOOD, GOOD], at="AAA")
        status, text = self.judge()
        self.assertEqual(status, 2, text)
        self.assertIn("| 0 of 1 | 0 of 2 |", text)

    def test_zed_was_running(self):
        self.hung()
        self.put("2.4.5", 1, [GOOD, GOOD])
        self.put("2.4.5", 2, [GOOD, GOOD], zed="active")
        self.assertEqual(self.judge()[0], 2)

    def test_a_control_with_no_evidence_is_no_verdict(self):
        """Four hangs in five are enough, but not beside a trial that shows nothing."""
        for n in range(1, 5):
            self.put("ubuntu", n, [HUNG])
        for n in range(1, 6):
            self.put("2.4.5", n, [GOOD, GOOD])
        for i, change in enumerate(({"clear_rc": "125"}, {"state_after_clear": None, "write_after_clear": None}, {"write_after_clear": ""}, {"state_after_clear": "unknown"}, {"write_after_clear": "failed"})):
            self.put("ubuntu", 5, [but(GOOD, **change)])
            self.assertEqual(self.judge(jobs=5)[0], (2, 2, 2, 2, 0)[i], change)
            shutil.rmtree(os.path.join(self.root, "ubuntu-5"))

    def test_the_lower_limit(self):
        self.assertAlmostEqual(c.binom_lower(10, 10), 0.05 ** 0.1, places=4)
        self.assertAlmostEqual(c.binom_lower(1, 1), 0.05, places=4)
        self.assertAlmostEqual(c.binom_lower(8, 10), 0.4931, places=3)
        self.assertEqual(c.binom_lower(0, 10), 0.0)


if __name__ == "__main__":
    unittest.main()
