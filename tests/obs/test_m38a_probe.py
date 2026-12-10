#!/usr/bin/env python3
"""Tests of m38a_probe.py, the helpers and the judge of the M3.8a probes."""
import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import m38a_probe as m  # noqa: E402

MIB = 1 << 20


def kv(pairs):
    return dict(pairs)


def read_line(t0, secs, err=0):
    return "%.6f\t%.6f\t%s\n" % (t0, secs, err)


class ReadsTests(unittest.TestCase):
    def test_reads_that_go_on_through_the_window(self):
        lines = [read_line(100 + i * 0.5, 0.002) for i in range(40)]
        k = kv(m.reads(lines, 101.0, 119.0))
        self.assertEqual(k["n"], "36")
        self.assertEqual(k["errors"], "0")
        self.assertEqual(k["p50_ms"], "2.00")
        self.assertLess(float(k["gap_s"]), 0.6)

    def test_a_read_held_through_the_window_is_one_long_gap(self):
        # The planted fault of check 2: the reads are held as well. The
        # one in flight at the start ends only after the window.
        lines = [read_line(100, 0.002), read_line(100.5, 30.0)]
        k = kv(m.reads(lines, 105.0, 125.0))
        self.assertEqual(k["n"], "0")
        self.assertEqual(k["gap_s"], "20.00")

    def test_errors_and_short_reads_count(self):
        lines = [read_line(100, 0.001, 5), read_line(101, 0.001, "short"), read_line(102, 0.001)]
        self.assertEqual(kv(m.reads(lines, 100, 103))["errors"], "2")

    def test_garbage_lines_are_skipped(self):
        self.assertEqual(kv(m.reads(["x\n", "1\t2\n", ""], 0, 10))["n"], "0")


class FilledTests(unittest.TestCase):
    def test_first_delay_and_first_block(self):
        lines = []
        total = 0
        t = 100.0
        for secs in [0.001] * 10 + [0.05] * 5 + [30.0, 0.001]:
            total += MIB
            lines.append("%.3f\t%.6f\t%d\t%d\t0\n" % (t, secs, MIB, total))
            t += secs + 0.001
        k = kv(m.filled(lines, 100.0))
        self.assertEqual(k["writes"], "17")
        self.assertEqual(k["mib_before_delay"], "10.0")
        self.assertEqual(k["mib_before_block"], "15.0")
        self.assertEqual(k["longest_write_s"], "30.00")
        self.assertEqual(k["errors"], "0")

    def test_writes_before_the_start_do_not_count(self):
        lines = ["90.0\t5.0\t1048576\t1048576\t0\n", "100.5\t0.001\t1048576\t2097152\t5\n"]
        k = kv(m.filled(lines, 100.0))
        self.assertEqual((k["writes"], k["errors"], k["first_block_s"]), ("1", "1", "-"))


PG_OK = """pgbench (16.4)
progress: 1000.000 s, 500.0 tps, lat 15.9 ms stddev 3.1, 0 failed
progress: 1005.000 s, 510.0 tps, lat 15.9 ms stddev 3.1, 0 failed
progress: 1010.000 s, 120.0 tps, lat 60.0 ms stddev 3.1, 0 failed
progress: 1015.000 s, 0.0 tps, lat -nan ms stddev -nan, 0 failed
progress: 1020.000 s, 0.0 tps, lat -nan ms stddev -nan, 0 failed
progress: 1025.000 s, 0.0 tps, lat -nan ms stddev -nan, 0 failed
progress: 1030.000 s, 300.0 tps, lat 1000.0 ms stddev 3.1, 0 failed
progress: 1035.000 s, 505.0 tps, lat 15.0 ms stddev 3.1, 0 failed
"""


class PgbenchTests(unittest.TestCase):
    def test_a_clean_run(self):
        k = kv(m.pgbench(PG_OK.splitlines(), "0", 995, 1006, 1026, 1040))
        self.assertEqual(k["tps_before"], "505.0")
        self.assertEqual(k["hold_zero_from_s"], "9.0")
        self.assertEqual(k["hold_zero_intervals"], "3")
        self.assertEqual(k["resume_s"], "4.0")
        self.assertEqual(k["app_errors"], "0")

    def test_an_aborted_client_is_an_application_error(self):
        # The planted fault of check 1 (application): what pgbench prints
        # for a script that fails (SELECT 1/0), and its exit status 2.
        err = PG_OK + ("pgbench: error: client 0 script 0 aborted in command 0 query 0: "
                       "ERROR:  division by zero\n")
        k = kv(m.pgbench(err.splitlines(), "2", 995, 1006, 1026, 1040))
        self.assertEqual(k["client_errors"], "1")
        self.assertEqual(k["app_errors"], "2")
        self.assertIn("division by zero", k["first_error"])
        ok, why = m.pin_app(k)
        self.assertFalse(ok, why)

    def test_server_errors_count(self):
        server = ["LOG:  checkpoint starting: time\n", "PANIC:  could not fsync file\n"]
        k = kv(m.pgbench(PG_OK.splitlines(), "0", 995, 1006, 1026, 1040, server))
        self.assertEqual((k["server_errors"], k["app_errors"]), ("1", "1"))

    def test_no_progress_after_the_release_is_no_resume(self):
        k = kv(m.pgbench(PG_OK.splitlines()[:5], "0", 995, 1006, 1026, 1040))
        self.assertEqual(k["resume_s"], "-")
        self.assertFalse(m.pin_resume(k)[0])


def txgs(rows):
    head = "txg      birth            state ndirty       nread        nwritten     reads    writes   otime        qtime        wtime        stime\n"
    return head + "".join("%d 1 %s %d 0 %d 0 0 1 1 1 1\n" % r for r in rows)


def dmu_tx(delay, over, throttle=0, reserve=0):
    return ("13 1 0x01 13 3536 1 1\nname type data\n"
            "dmu_tx_assigned 4 100\ndmu_tx_delay 4 0\ndmu_tx_error 4 0\ndmu_tx_suspended 4 0\n"
            "dmu_tx_memory_reserve 4 %d\n"
            "dmu_tx_dirty_throttle 4 %d\ndmu_tx_dirty_delay 4 %d\ndmu_tx_dirty_over_max 4 %d\n"
            % (reserve, throttle, delay, over))


def arc(anon, c=4096 * MIB, throttled=0):
    return "c 4 %d\nsize 4 %d\nanon_size 4 %d\nmemory_throttle_count 4 %d\n" % (c, c, anon, throttled)


STATUS = """  pool: m38a
 state: %s
config:

\tNAME           STATE     READ WRITE CKSUM  SLOW
\tm38a           %s         0     0     0     -
\t  m38a-main    %s         0     %d     0     %d
\tlogs
\t  loop5        ONLINE       0     0     0     0

errors: No known data errors
"""


def status_text(state="ONLINE", werr=0, slow=0, vstate="ONLINE"):
    return STATUS % (state, state, vstate, werr, slow)


def sample(t, name, text):
    return "@@ %.3f %s\n%s" % (t, name, text if text.endswith("\n") else text + "\n")


class TimelineTests(unittest.TestCase):
    def held(self, commit_in_hold=False):
        out = ""
        # Before the hold: group 10 commits, 11 syncs.
        out += sample(95, "txgs", txgs([(10, "C", 5 * MIB, 6 * MIB), (11, "S", 4 * MIB, 0), (12, "O", MIB, 0)]))
        out += sample(95, "dmu_tx", dmu_tx(0, 0))
        out += sample(95, "dm_inflight", "0 0")
        out += sample(95, "dm_stat", "100 0 800 0 50 0 400 0 0 0 0")
        out += sample(95, "arc", arc(10 * MIB, 2048 * MIB))
        out += sample(110, "dm_stat", "150 0 1200 0 60 0 480 0 0 0 0")
        out += sample(130, "txgs", txgs([(10, "C", 5 * MIB, 6 * MIB), (11, "S", 4 * MIB, 0),
                                          (12, "Q", 300 * MIB, 0), (13, "O", 700 * MIB, 0)]))
        out += sample(130, "dmu_tx", dmu_tx(7, 0, 0, 3))
        out += sample(130, "arc", arc(1004 * MIB))

        out += sample(130, "dm_inflight", "0 12")
        out += sample(130, "status", status_text(slow=3))
        out += sample(130, "events", "42")
        rows = [(10, "C", 5 * MIB, 6 * MIB), (11, "C" if commit_in_hold else "S", 4 * MIB, 0),
                (12, "Q", 300 * MIB, 0), (13, "O", 1200 * MIB, 0)]
        out += sample(190, "txgs", txgs(rows))
        out += sample(190, "dmu_tx", dmu_tx(20, 5, 1, 3))
        out += sample(190, "arc", arc(1504 * MIB, throttled=4))
        out += sample(190, "dm_inflight", "1 20")
        out += sample(190, "dm_stat", "180 0 1440 0 60 0 480 0 0 0 0")
        out += sample(210, "status", status_text(werr=0, slow=9, vstate="DEGRADED"))
        return out

    def test_a_hold_that_held(self):
        k = kv(m.timeline(self.held(), 100, 200))
        self.assertEqual(k["anon_max_mib"], "1504.0")
        self.assertEqual(k["arc_memory_throttle"], "4")
        self.assertEqual(k["arc_c_at_hold_mib"], "2048.0")
        self.assertEqual(k["largest_group_kstat"], "txg 10: 6.0 MiB written, 5.0 MiB dirty")
        self.assertEqual((k["tx_memory_reserve"], k["dirty_at_memory_reserve_mib"]), ("3", "1004.0"))
        self.assertEqual(k["tx_dirty_delay"], "20")
        self.assertEqual(k["tx_dirty_over_max"], "5")
        self.assertEqual(k["dirty_at_first_delay_mib"], "1004.0")
        self.assertEqual(k["t_first_delay_s"], "30.0")
        self.assertEqual(k["dirty_at_over_max_mib"], "1504.0")
        self.assertEqual(k["inflight_writes_max"], "20")
        self.assertEqual(k["dev_reads"], "80")
        # Ten writes ended before the grace was over, none after.
        self.assertEqual(k["dev_writes_done"], "0")
        self.assertEqual(k["txgs_committed"], "0")
        self.assertEqual(k["vdev_states"], "loop5=ONLINE m38a-main=ONLINE m38a=ONLINE")
        self.assertEqual(k["slow_ios_max"], "3")
        self.assertEqual(k["events_max"], "42")
        self.assertEqual(k["after_states"], "loop5=ONLINE m38a-main=DEGRADED m38a=ONLINE pool=ONLINE")
        self.assertTrue(m.pin_nocommit(k)[0])

    def test_a_group_committed_during_the_hold_is_caught(self):
        # The planted fault of check 3's second pin: the writes were not
        # held (ctl_nohold), so groups commit.
        k = kv(m.timeline(self.held(commit_in_hold=True), 100, 200))
        self.assertEqual((k["txgs_committed"], k["txgs_committed_list"]), ("1", "11"))
        self.assertFalse(m.pin_nocommit(k)[0])

    def test_a_group_committed_just_after_the_start_is_in_the_grace(self):
        k = kv(m.timeline(self.held(commit_in_hold=True), 100, 200, grace=95))
        self.assertEqual(k["txgs_committed"], "0")

    def test_a_group_born_and_committed_between_two_samples_counts(self):
        # `zpool sync` or a sync task with no hold: the group is never
        # read open.
        text = (sample(110, "txgs", txgs([(10, "C", MIB, MIB), (11, "O", 0, 0)]))
                + sample(140, "txgs", txgs([(10, "C", MIB, MIB), (11, "C", 0, 0), (12, "C", MIB, MIB),
                                            (13, "O", 0, 0)])))
        k = kv(m.timeline(text, 100, 150, grace=10))
        self.assertEqual((k["txgs_committed"], k["txgs_committed_list"]), ("2", "11,12"))

    def test_an_empty_file_measures_nothing(self):
        k = kv(m.timeline("", 100, 200))
        self.assertEqual((k["anon_max_mib"], k["dev_reads"], k["inflight_writes_max"]), ("-", "-", "-"))


class StatusTests(unittest.TestCase):
    def test_rows(self):
        st, vdevs = m.status(status_text(state="SUSPENDED", werr=7, vstate="FAULTED").splitlines())
        self.assertEqual(st, "SUSPENDED")
        self.assertEqual(vdevs[1], ("m38a-main", "FAULTED", 0, 7, 0, 0))
        self.assertEqual(len(vdevs), 3)

    def test_without_the_slow_column(self):
        text = status_text().replace("  SLOW", "").replace("     -\n", "\n")
        _st, vdevs = m.status([l.rsplit(" ", 1)[0] if "loop5" in l or "main" in l else l
                               for l in text.splitlines()])
        self.assertEqual([v[1] for v in vdevs], ["ONLINE", "ONLINE", "ONLINE"])


def bio(t, sector, nsect, rwbs="WS"):
    return "  z_wr_iss-123 [001] ..... %.6f: block_bio_queue: 253,0 %s %d + %d [z_wr_iss]\n" % (t, rwbs, sector, nsect)


def mark(t, what, epoch):
    return "  bash-9 [000] ..... %.6f: tracing_mark_write: m38a %s %.6f\n" % (t, what, epoch)


RING = 256  # label 0's uberblock ring, in sectors


class GroupsTests(unittest.TestCase):
    def trace(self):
        # Mono clock 10.0 is epoch 1000.0.
        out = [mark(10.0, "start", 1000.0)]
        # Group A (before the hold): two blocks in region 2, one in 3.
        out += [bio(11.0, 2 * 8192, 8), bio(11.1, 2 * 8192 + 8, 8), bio(11.2, 3 * 8192, 16),
                bio(11.3, 0, 0, "FWS"), bio(11.4, RING + 8 * 5, 8, "WFS")]
        # Group B: open at the hold (h0 = 1005), one write before it,
        # two queued while held, more after the release (h1 = 1020).
        out += [bio(14.0, 10 * 8192, 2048), bio(16.0, 11 * 8192, 8), bio(17.0, 12 * 8192, 8),
                bio(30.5, 13 * 8192, 8), bio(30.6, RING + 8 * 6, 8, "WFS")]
        # Group C after the release, a discard and a read in it.
        out += [bio(31.0, 20 * 8192, 8), bio(31.1, 21 * 8192, 64, "DS"), bio(31.2, 22 * 8192, 8, "RS"),
                "CPU:1 [LOST 3 EVENTS]\n", bio(31.3, RING + 8 * 7, 8, "WFS")]
        return out

    def test_cut_at_the_ring(self):
        gs, lost, marks, discards, flushes = m.groups(self.trace(), 1005.0, 1020.0)
        self.assertEqual((len(gs), lost, discards, flushes), (3, 3, 1, 1))
        self.assertEqual(marks, {"start": 1000.0})
        a, b, c = gs
        self.assertEqual((a.writes, len(a.blocks), sorted(a.regions)), (4, 5, [0, 2, 3]))
        self.assertEqual((a.slot, b.slot, c.slot), (5, 6, 7))
        self.assertAlmostEqual(a.end, 1001.4)
        # One write of 1 MiB: 256 blocks of 4 KiB in one region.
        self.assertEqual((b.before_writes, len(b.before_blocks), len(b.before_regions)), (1, 256, 1))
        self.assertEqual((b.held_writes, sorted(b.held_regions)), (2, [11, 12]))
        self.assertEqual(sorted(b.regions), [0, 10, 11, 12, 13])

    def test_summary(self):
        gs, lost, _marks, discards, flushes = m.groups(self.trace(), 1005.0, 1020.0)
        k = kv(m.group_summary(gs, 1005.0, 1020.0, lost, discards, flushes))
        self.assertEqual(k["n"], "3")
        self.assertEqual(k["largest_before_hold_regions"], "3")
        self.assertEqual(k["open_at_hold_before"], "1 writes, 256 blocks of 4 KiB, 1 regions of 4 MiB")
        self.assertEqual(k["open_at_hold_held"], "2 writes into 2 regions of 4 MiB")
        self.assertEqual(k["writes_queued_in_hold"], "2")
        self.assertEqual(k["after_release_2"][:8], "2 writes")
        self.assertNotIn("after_release_3", k)
        self.assertTrue(k["in_flight_union"].startswith("6 regions of 4 MiB"), k["in_flight_union"])
        self.assertTrue(k["largest_by_regions"].startswith("5 writes, 1.0 MiB, 260 blocks"), k["largest_by_regions"])
        rows = list(m.group_rows(gs))
        self.assertEqual(len(rows), 4)
        self.assertEqual(rows[1].split("\t")[6], "3")

    def test_a_block_that_straddles_is_two(self):
        g = m.Group(0)
        g.add(1.0, 7, 2, 10, 20)  # bytes 3584 to 4607
        self.assertEqual(sorted(g.blocks), [0, 1])
        g.add(1.0, 8192 - 1, 2, 10, 20)
        self.assertEqual(sorted(g.regions), [0, 1])

    def test_no_marker_no_clock(self):
        self.assertEqual(m.groups([bio(1.0, 0, 8)], 0, 1)[0], [])

    def test_a_partitioned_device_shifts_the_ring(self):
        lines = [mark(1.0, "start", 100.0), bio(2.0, 2048 + RING, 8), bio(3.0, RING, 8), bio(4.0, 2048 + RING + 8, 8)]
        gs = m.groups(lines, 1000, 1001, 2048)[0]
        self.assertEqual([g.writes for g in gs], [1, 2])


def cmd_line(name, need, began, ran, rc, outcome, gone="-"):
    return "%s\t%s\t%.1f\t%.1f\t%s\t%s\t%s\n" % (name, need, began, ran, rc, outcome, gone)


class CmdsTests(unittest.TestCase):
    def test_during_a_hold(self):
        lines = ["name\tneeds\tbegan\tran\trc\toutcome\tgone\n",
                 cmd_line("status", 0, 150, 0.1, 0, "ended"),
                 cmd_line("sync", 1, 151, 20, 124, "stuck", "205.0"),
                 cmd_line("snapshot", 1, 172, 20, 124, "killed"),
                 cmd_line("create", 1, 193, 20, 0, "ended")]
        k = kv(m.cmds(lines, 100, 200))
        self.assertEqual(k["cmd_status"], "began 50 s into the hold: rc 0 after 0.1 s, during the hold")
        self.assertIn("gone 5.0 s after the release", k["cmd_sync"])
        self.assertIn("killed at its limit", k["cmd_snapshot"])
        self.assertIn("after the release (+13.0 s)", k["cmd_create"])
        self.assertEqual((k["cmd_status_returned"], k["cmd_sync_waited"], k["cmd_all_ended"]), ("yes", "yes", "yes"))

    def test_with_no_hold_the_syncs_return(self):
        # The planted fault of check 4: no hold, so nothing waits.
        lines = [cmd_line("status", 0, 150, 0.1, 0, "ended"), cmd_line("sync", 1, 151, 0.3, 0, "ended")]
        k = kv(m.cmds(lines, 100, 200))
        self.assertEqual(k["cmd_sync_waited"], "no")
        self.assertFalse(m.pin_waited(k)[0])

    def test_one_that_never_ends(self):
        lines = [cmd_line("status", 0, 150, 10, 124, "stuck"), cmd_line("export", 1, 151, 20, 124, "stuck")]
        k = kv(m.cmds(lines, 100, 200))
        self.assertEqual((k["cmd_status_returned"], k["cmd_all_ended"]), ("no", "no"))
        self.assertIn("still there at the end", k["cmd_export"])

    def test_commands_begun_after_the_release_are_not_judged(self):
        k = kv(m.cmds([cmd_line("sync", 1, 250, 0.1, 0, "ended")], 100, 200))
        self.assertEqual((k["cmd_sync_waited"], k["cmd_all_ended"], k["cmd_status_returned"]), ("-", "-", "-"))


class JudgeTests(unittest.TestCase):
    def results(self, text):
        d = tempfile.mkdtemp()
        p = os.path.join(d, "results.tsv")
        with open(p, "w") as f:
            f.write(text)
        return p

    def test_pins_and_controls(self):
        p = self.results("main_app_errors\t0\nmain_pool_errors_max\t0\nmain_pool_errors_after\t0\n"
                         "main_pool_state_after\tONLINE\nmain_resume_s\t5.0\nmain_reads_n\t900\n"
                         "main_reads_errors\t0\nmain_reads_gap_s\t0.3\nmain_dev_reads\t880\n"
                         "main_failmode\twait\nmain_txgs_committed\t0\nmain_cmd_status_returned\tyes\n"
                         "main_cmd_sync_waited\tyes\nmain_cmd_all_ended\tyes\n"
                         "ctl_rh_reads_n\t0\nctl_rh_reads_errors\t0\nctl_rh_reads_gap_s\t40.0\nctl_rh_dev_reads\t0\n"
                         "ctl_param_failmode\tcontinue\n")
        for pin in m.PINS:
            self.assertTrue(m.judge(p, "main_", pin).startswith("PASS: "), pin)
        self.assertTrue(m.control(p, "ctl_rh_", "reads").startswith("CAUGHT: 0 reads"))
        self.assertTrue(m.control(p, "ctl_param_", "param").startswith("CAUGHT: "))
        self.assertTrue(m.control(p, "main_", "reads").startswith("MISSED: "))

    def test_a_missing_key_fails_and_says_which(self):
        p = self.results("main_pool_errors_max\t0\n")
        self.assertEqual(m.judge(p, "main_", "pool"), "FAIL: no measurement: pool_errors_after")
        self.assertEqual(m.judge(p, "main_", "reads"), "FAIL: no measurement: reads_n")

    def test_pool_errors_fail(self):
        # The planted fault of check 1 (pool): writes failed by dm-flakey.
        p = self.results("x_pool_errors_max\t12\nx_pool_errors_after\t12\nx_pool_state_after\tSUSPENDED\n")
        self.assertTrue(m.control(p, "x_", "pool").startswith("CAUGHT: pool errors during 12"))

    def test_the_command_line(self):
        p = self.results("main_failmode\twait\n")
        r = subprocess.run([sys.executable, os.path.join(HERE, "m38a_probe.py"), "judge", p, "main_", "param"],
                           capture_output=True, text=True)
        self.assertEqual((r.returncode, r.stdout), (0, "PASS: zfs_deadman_failmode reads 'wait'\n"))
        r = subprocess.run([sys.executable, os.path.join(HERE, "m38a_probe.py"), "nonsense"],
                           capture_output=True, text=True)
        self.assertEqual(r.returncode, 64)


class ProcessTests(unittest.TestCase):
    def test_reader_filler_verify(self):
        with tempfile.TemporaryDirectory() as d:
            data = os.path.join(d, "data")
            with open(data, "wb") as f:
                f.write(os.urandom(4 * 4096))
            stop = os.path.join(d, "stop")
            log = os.path.join(d, "reads.tsv")
            t = threading.Thread(target=m.reader, args=(data, log, stop, 0.001, 4096))
            t.start()
            time.sleep(0.2)
            open(stop, "w").close()
            t.join(10)
            with open(log) as f:
                k = kv(m.reads(f, 0, time.time() + 1))
            self.assertGreater(int(k["n"]), 5)
            self.assertEqual(k["errors"], "0")
            os.unlink(stop)
            out = os.path.join(d, "fill")
            flog = os.path.join(d, "fill.tsv")
            m.filler(out, flog, stop, 4096, 10 * 4096, 3)
            self.assertEqual(m.verify(out, 4096), "chunks=10 bad=0")
            with open(out, "r+b") as f:
                f.seek(4096 * 4 + 7)
                f.write(b"\0")
            self.assertEqual(m.verify(out, 4096), "chunks=10 bad=1")
            with open(flog) as f:
                self.assertEqual(kv(m.filled(f, 0))["bytes"], str(10 * 4096))


if __name__ == "__main__":
    unittest.main()
