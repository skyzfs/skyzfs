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


def dmu_tx(delay, over, throttle=0, reserve=0, quota=0):
    return ("13 1 0x01 13 3536 1 1\nname type data\n"
            "dmu_tx_assigned 4 100\ndmu_tx_delay 4 0\ndmu_tx_error 4 0\ndmu_tx_suspended 4 0\n"
            "dmu_tx_memory_reserve 4 %d\n"
            "dmu_tx_dirty_throttle 4 %d\ndmu_tx_dirty_delay 4 %d\ndmu_tx_dirty_over_max 4 %d\n"
            "dmu_tx_quota 4 %d\n"
            % (reserve, throttle, delay, over, quota))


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
        out += sample(95, "dm_held", "0 33554432 delay 0 0 0")
        out += sample(95, "dm_stat", "100 0 800 0 50 0 400 0 0 0 0")
        out += sample(95, "arc", arc(10 * MIB, 2048 * MIB))
        out += sample(110, "dm_stat", "150 0 1200 0 60 0 480 0 0 0 0")
        out += sample(130, "txgs", txgs([(10, "C", 5 * MIB, 6 * MIB), (11, "S", 4 * MIB, 0),
                                          (12, "Q", 300 * MIB, 0), (13, "O", 700 * MIB, 0)]))
        out += sample(130, "dmu_tx", dmu_tx(7, 0, 0, 3))
        out += sample(130, "arc", arc(1004 * MIB))

        out += sample(130, "dm_inflight", "0 12")
        out += sample(130, "dm_held", "0 33554432 delay 0 37 0")
        out += sample(95, "zil", "1 1 0x01 2 3 4 5\nname type data\nzil_commit_count 4 10\n"
                                 "zil_itx_metaslab_normal_bytes 4 0\nzil_itx_metaslab_slog_bytes 4 1048576\n")
        out += sample(190, "zil", "1 1 0x01 2 3 4 5\nname type data\nzil_commit_count 4 25\n"
                                  "zil_itx_metaslab_normal_bytes 4 3145728\nzil_itx_metaslab_slog_bytes 4 9437184\n")
        out += sample(130, "status", status_text(slow=3))
        out += sample(130, "events", "42")
        rows = [(10, "C", 5 * MIB, 6 * MIB), (11, "C" if commit_in_hold else "S", 4 * MIB, 0),
                (12, "Q", 300 * MIB, 0), (13, "O", 1200 * MIB, 0)]
        out += sample(190, "txgs", txgs(rows))
        out += sample(190, "dmu_tx", dmu_tx(20, 5, 1, 3, 2))
        out += sample(190, "arc", arc(1504 * MIB, throttled=4))
        out += sample(190, "dm_inflight", "1 20")
        out += sample(190, "dm_held", "0 33554432 delay 1 52 0")
        # A status that could not be read is no sample.
        out += sample(195, "dm_held", "device-mapper: status ioctl on m38a-main failed")
        # After the release: not in the hold.
        out += sample(205, "dm_held", "0 33554432 delay 0 90")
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
        # The writers sent to wait for want of space: first seen at 190.
        self.assertEqual((k["tx_quota"], k["dirty_at_quota_mib"], k["t_quota_s"]), ("2", "1504.0", "90.0"))
        self.assertEqual(k["inflight_writes_max"], "20")
        self.assertEqual((k["held_writes_max"], k["held_reads_max"]), ("52", "1"))
        self.assertEqual((k["zil_commit_count_hold"], k["zil_metaslab_normal_mib_hold"],
                          k["zil_metaslab_slog_mib_hold"], k["zil_indirect_mib_hold"]), ("15", "3.0", "8.0", "-"))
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
        self.assertEqual(k["held_writes_max"], "-")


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
                         "main_cmd_sync_waited\tyes\nmain_cmd_all_ended\tyes\nmain_reader_stalls\t0\n"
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


class ResumeTests(unittest.TestCase):
    def test_the_words_say_within(self):
        ok, why = m.pin_resume({"resume_s": "4.7"})
        self.assertTrue(ok)
        self.assertIn("within 4.7 s of the release", why)

    def test_a_release_at_the_end_measures_nothing(self):
        # The release moved to the end of the run (the control before
        # M3.8a-2): no progress follows it, so the pin fails for want of
        # resume_s, which a control may not count (ResumeControlTests).
        err = PG_OK.splitlines()
        k = kv(m.pgbench(err, "0", 995, 1006, 1040, 1040))
        self.assertEqual(kv(m.pgbench(err, "0", 995, 1006, 1026, 1040))["resume_s"], "4.0")
        self.assertEqual(k["resume_s"], "-")
        self.assertEqual(m.pin_resume(k), (False, "no measurement: resume_s (-)"))


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)


class StuckTests(unittest.TestCase):
    def proc(self):
        d = tempfile.mkdtemp()
        tasks = [
            (1, "systemd", "S", 0, "", ""),
            (200, "txg_sync", "D", 2, "txg_sync_thread", "[<0>] cv_wait_common+0x1\n[<0>] txg_sync_thread+0x2\n"),
            (300, "rm", "D", 250, "txg_wait_synced", "[<0>] txg_wait_synced+0x9\n"),
            (250, "bash", "S", 1, "do_wait", "[<0>] do_wait+0x1\n"),
            (400, "a b) (c", "D", 1, "io_schedule", None),
            (500, "zombie", "Z", 250, "", ""),
        ]
        for pid, comm, state, ppid, wchan, stack in tasks:
            base = os.path.join(d, str(pid))
            write(os.path.join(base, "stat"), "%d (%s) %s %d 1 1 0 -1\n" % (pid, comm, state, ppid))
            write(os.path.join(base, "wchan"), wchan)
            if stack is not None:
                write(os.path.join(base, "stack"), stack)
            with open(os.path.join(base, "cmdline"), "wb") as f:
                f.write(b"" if comm == "txg_sync" else comm.encode() + b"\0-f\0x\0")
        # A thread of a process in D while its leader sleeps.
        write(os.path.join(d, "600", "stat"), "600 (python3) S 250 1 1 0 -1\n")
        write(os.path.join(d, "600", "task", "600", "stat"), "600 (python3) S 250 1 1 0 -1\n")
        write(os.path.join(d, "600", "task", "601", "stat"), "601 (python3) D 250 1 1 0 -1\n")
        write(os.path.join(d, "600", "task", "601", "wchan"), "zfs_write")
        write(os.path.join(d, "self", "stat"), "garbage")
        write(os.path.join(d, "700", "stat"), "not a stat line")
        return d

    def test_the_tasks_in_d_and_the_tree(self):
        ts = m.stuck(self.proc(), ["250", "300", "999"])
        self.assertEqual([t["pid"] for t in ts], [200, 250, 300, 400, 601])
        by = {t["pid"]: t for t in ts}
        self.assertEqual((by[400]["comm"], by[400]["state"], by[400]["ppid"]), ("a b) (c", "D", 1))
        self.assertEqual(by[200]["cmdline"], "[txg_sync]")
        self.assertEqual(by[300]["cmdline"], "rm -f x")
        self.assertEqual(by[601]["wchan"], "zfs_write")
        self.assertTrue(by[250]["given"])
        self.assertFalse(by[200]["given"])

    def test_the_report(self):
        text, pairs = m.stuck_report(m.stuck(self.proc(), ["250", "300"]))
        k = kv(pairs)
        self.assertEqual(k["stuck_d"], "4")
        self.assertEqual(k["stuck_list"], "txg_sync:200@txg_sync_thread rm:300@txg_wait_synced "
                                          "a b) (c:400@io_schedule python3:601@zfs_write")
        self.assertEqual(k["stuck_tree"], "250:bash:S 300:rm:D")
        self.assertIn("== pid 300 ppid 250 state D comm rm wchan txg_wait_synced (given)\n", text)
        self.assertIn("[<0>] txg_wait_synced+0x9\n", text)
        self.assertIn("stack: unreadable", text)

    def test_nothing_stuck(self):
        d = tempfile.mkdtemp()
        text, pairs = m.stuck_report(m.stuck(d))
        self.assertEqual((text, kv(pairs)), ("", {"stuck_d": "0", "stuck_list": "-", "stuck_tree": "-"}))

    def test_the_list_is_cut(self):
        ts = [{"pid": i, "comm": "z", "state": "D", "ppid": 1, "wchan": "w", "cmdline": "z", "stack": "",
               "given": False} for i in range(m.STUCK_LIST + 3)]
        self.assertTrue(kv(m.stuck_report(ts)[1])["stuck_list"].endswith(" and 3 more"))

    def test_the_command_line_on_this_machine(self):
        out = os.path.join(tempfile.mkdtemp(), "stuck.txt")
        r = subprocess.run([sys.executable, os.path.join(HERE, "m38a_probe.py"), "stuck", "/proc", out,
                            str(os.getpid())], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        k = kv(l.split("\t", 1) for l in r.stdout.splitlines())
        self.assertIn("%d:" % os.getpid(), k["stuck_tree"])
        self.assertTrue(os.path.exists(out))


class LimitPinTests(unittest.TestCase):
    def test_a_course_cut_cleanly_is_caught(self):
        k = {"rc": "124", "left": "0", "evidence": "9"}
        self.assertFalse(m.pin_limit(k)[0])

    def test_anything_else_is_missed(self):
        for k in ({"rc": "0", "left": "0", "evidence": "9"},
                  {"rc": "124", "left": "1", "evidence": "9"},
                  {"rc": "124", "left": "0", "evidence": "0"},
                  {"rc": "124"}, {}):
            self.assertTrue(m.pin_limit(k)[0], k)


LIMIT_SH = os.path.join(HERE, "m38a-limit.sh")


def limited(script, timeout=60):
    """Run SCRIPT in bash with m38a-limit.sh sourced; its stdout."""
    r = subprocess.run(["bash", "-c", '. "$0"; ' + script, LIMIT_SH], capture_output=True, text=True,
                       timeout=timeout)
    return r.returncode, r.stdout


class LimitShellTests(unittest.TestCase):
    def test_a_course_that_ends_gives_its_status(self):
        rc, out = limited('on_hang() { echo CALLED; }; run_limited 10 on_hang bash -c "exit 7"; echo "rc=$?"')
        self.assertEqual(out, "rc=7\n")

    def test_a_course_that_does_not_end_is_cut(self):
        # The planted fault: a course that ignores TERM and never ends.
        rc, out = limited(
            'on_hang() { echo "hang $1 tree $(tree_pids "$1" | wc -l)"; }\n'
            'planted() { trap "" TERM; sleep 600 & wait; }\n'
            't0=$(date +%s); planted & limit_wait $! 2 on_hang; echo "rc=$?"\n'
            'echo "took $(( $(date +%s) - t0 ))"\n'
            'echo "left=[$LIMITED_LEFT] alive=$(left_pids $LIMITED_TREE | wc -l) tree=$(echo $LIMITED_TREE | wc -w)"')
        lines = out.splitlines()
        self.assertRegex(lines[0], r"^hang \d+ tree 2$")
        self.assertEqual(lines[1], "rc=124")
        self.assertLess(int(lines[2].split()[1]), 20)
        self.assertEqual(lines[3], "left=[] alive=0 tree=2")

    def test_evidence_that_hangs_is_cut_too(self):
        # The planted fault: what writes the evidence is caught by what
        # holds the course (a read of a pool's kstat on a wedged pool).
        rc, out = limited(
            'LIMITED_EVIDENCE_S=2; on_hang() { sleep 600; }\n'
            't0=$(date +%s); sleep 600 & limit_wait $! 1 on_hang; echo "rc=$? evidence=$LIMITED_EVIDENCE"\n'
            'echo "took $(( $(date +%s) - t0 ))"')
        lines = out.splitlines()
        self.assertEqual(lines[0], "rc=124 evidence=cut")
        self.assertLess(int(lines[1].split()[1]), 20)

    def test_evidence_that_ends(self):
        rc, out = limited('on_hang() { :; }; sleep 600 & limit_wait $! 1 on_hang; echo "rc=$? evidence=$LIMITED_EVIDENCE"')
        self.assertEqual(out, "rc=124 evidence=ended\n")

    def test_the_tree(self):
        rc, out = limited('bash -c "sleep 30 & sleep 30 & wait" & p=$!; sleep 1; tree_pids $p | wc -l; '
                          'kill $(tree_pids $p)')
        self.assertEqual(out.strip(), "3")

    def test_states(self):
        rc, out = limited('task_state $$; echo "[$(task_state 999999999)]"; left_pids $$ 999999999')
        lines = out.splitlines()
        self.assertIn(lines[0], ("R", "S"))
        self.assertEqual(lines[1:], ["[]", lines[2]])
        self.assertEqual(len(lines), 3)


class AgeTests(unittest.TestCase):
    def test_rounds_leave_holes(self):
        d = os.path.join(tempfile.mkdtemp(), "age")
        r = dict(x.split("=") for x in m.age(d, 64 * 4096, 3, 1, 4096, 16384).split())
        files = os.listdir(d)
        self.assertEqual(int(r["files"]), len(files))
        self.assertEqual(int(r["bytes"]), sum(os.path.getsize(os.path.join(d, f)) for f in files))
        self.assertEqual(int(r["written"]) - int(r["deleted"]), int(r["bytes"]))
        # Three rounds: written past the total, about half of it deleted.
        self.assertGreater(int(r["written"]), 64 * 4096)
        self.assertGreater(int(r["deleted"]), 0)
        self.assertLess(int(r["bytes"]), 64 * 4096)
        self.assertEqual(m.age(os.path.join(tempfile.mkdtemp(), "a"), 0, 2), "files=0 bytes=0 written=0 deleted=0")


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


# The control of pin1_resume: writes held from 1006, the server stopped
# at 1036, the writes released at H1 = 1042, the server let go at
# H2 = 1117. pgbench's progress goes on at 0 tps until the server runs.
PG_LATE = "pgbench (18.7)\n" + "".join(
    "progress: %d.000 s, %s tps, lat 15.9 ms stddev 3.1, 0 failed\n" % (t, "0.0" if 1010 <= t <= 1115 else "480.0")
    for t in range(995, 1150, 5))


class ResumeControlTests(unittest.TestCase):
    def results(self, text):
        d = tempfile.mkdtemp()
        p = os.path.join(d, "results.tsv")
        with open(p, "w") as f:
            f.write(text)
        return p

    def test_a_late_resume_is_measured_and_caught(self):
        k = kv(m.pgbench(PG_LATE.splitlines(), "0", 995, 1006, 1042, 1147))
        self.assertEqual(k["resume_s"], "78.0")
        ok, why = m.pin_resume(k)
        self.assertFalse(ok, why)
        p = self.results("ctl_resume_resume_s\t%s\n" % k["resume_s"])
        self.assertEqual(m.control(p, "ctl_resume_", "resume"),
                         "CAUGHT: work resumed within 78.0 s of the release (from the 5 s progress grid)")

    def test_the_same_run_at_the_true_release_passes(self):
        k = kv(m.pgbench(PG_LATE.splitlines(), "0", 995, 1006, 1117, 1147))
        self.assertEqual(k["resume_s"], "3.0")
        self.assertTrue(m.pin_resume(k)[0])

    def test_a_control_without_its_measurement_is_missed(self):
        # What ctl1_resume_caught was before: the release moved to the end
        # of the run, so that no progress follows it and resume_s is "-".
        k = kv(m.pgbench(PG_OK.splitlines(), "0", 995, 1006, 1040, 1040))
        self.assertEqual(k["resume_s"], "-")
        p = self.results("ctl_resume_resume_s\t-\n")
        self.assertTrue(m.control(p, "ctl_resume_", "resume").startswith(
            "MISSED: the pin failed for want of a measurement"), m.control(p, "ctl_resume_", "resume"))
        p = self.results("")
        self.assertTrue(m.control(p, "ctl_resume_", "resume").startswith("MISSED: "))

    def test_a_resume_within_the_limit_is_missed(self):
        p = self.results("ctl_resume_resume_s\t4.7\n")
        self.assertTrue(m.control(p, "ctl_resume_", "resume").startswith("MISSED: work resumed within 4.7 s"))


def txg_row(txg, birth_s, state, ndirty, nwritten, sync_end_s):
    # birth, then otime qtime wtime stime adding up to the end of the sync.
    b = int(birth_s * 1e9)
    rest = int(sync_end_s * 1e9) - b
    return "%d %d %s %d 0 %d 0 1 %d %d %d %d\n" % (txg, b, state, ndirty, nwritten, rest - 3, 1, 1, 1)


def zil_line(t, normal, slog=0):
    return "%.3f zil_commit_count=1 zil_itx_metaslab_normal_bytes=%d zil_itx_metaslab_slog_bytes=%d\n" % (
        t, normal, slog)


class CostTests(unittest.TestCase):
    """Mono clock 10.0 is epoch 1000.0. Group 37 (slot 5) ends at mono 11.4
    before the hold (h0 = 1005); group 38 (slot 6) is open at the hold
    and ends at mono 30.6, after the release (h1 = 1020)."""

    def trace(self):
        out = [mark(10.0, "start", 1000.0)]
        # 37: 4 MiB of data and 2 MiB of the intent log's blocks.
        out += [bio(10.5, 2 * 8192, 8192), bio(11.0, 4 * 8192, 4096), bio(11.4, RING + 8 * 5, 8, "WFS")]
        # 38: 1 MiB before the hold, 3 MiB after the release.
        out += [bio(14.0, 10 * 8192, 2048), bio(30.5, 12 * 8192, 6144), bio(30.6, RING + 8 * 6, 8, "WFS")]
        return out

    def timeline(self):
        return (sample(1001.5, "txgs", "txg birth state ndirty nread nwritten reads writes otime qtime wtime stime\n"
                       + txg_row(37, 5.0, "C", 4 * MIB, 6 * MIB, 11.41)
                       + txg_row(38, 6.0, "S", MIB, 0, 0))
                + sample(1030.0, "txgs", txg_row(37, 5.0, "C", 4 * MIB, 6 * MIB, 11.41)
                         + txg_row(38, 6.0, "C", 2 * MIB, 9 * MIB, 30.61)
                         # Slot 6 again, 32 groups later: not this group.
                         + txg_row(70, 9.0, "C", MIB, MIB, 60.0)))

    def zils(self):
        # 2 MiB to the normal class during 37; 1 MiB during the hold; 0.5
        # MiB in the 0.1 s after the release.
        return m.zil_samples([zil_line(1000.5, 0), zil_line(1001.4, 2 * MIB), zil_line(1005.0, 2 * MIB),
                              zil_line(1020.0, 3 * MIB), zil_line(1020.6, 3.5 * MIB), "garbage\n"])

    def joined(self):
        gs = m.groups(self.trace(), 1005.0, 1020.0)[0]
        return m.cost(gs, m.trace_offset(self.trace()), m.txg_hist(self.timeline()), self.zils())

    def test_the_join(self):
        j = self.joined()
        self.assertEqual([r["txg"] if r else None for _g, r, _z in j], [37, 38])
        self.assertEqual([round(z / MIB, 2) for _g, _r, z in j], [2.0, 1.5])

    def test_a_group_with_no_row_near_it_is_not_joined(self):
        gs = m.groups(self.trace(), 1005.0, 1020.0)[0]
        j = m.cost(gs, m.trace_offset(self.trace()) + 10, m.txg_hist(self.timeline()), self.zils())
        self.assertEqual([r for _g, r, _z in j], [None, None])
        self.assertEqual(m.cost(gs, None, m.txg_hist(self.timeline()), [])[0][1:], (None, None))

    def test_the_summary(self):
        k = kv(m.cost_summary(self.joined(), self.zils(), 1005.0, 1020.0))
        self.assertEqual(k["joined"], "2 of 2 groups")
        self.assertEqual((k["stalled_txg"], k["stalled_trace_mib"], k["stalled_ndirty_mib"]), ("38", "4.0", "2.0"))
        self.assertEqual((k["stalled_gap_mib"], k["stalled_zil_normal_mib"], k["stalled_residual_mib"]),
                         ("2.0", "1.5", "0.5"))
        self.assertEqual((k["stalled_zil_normal_before_hold_mib"], k["stalled_zil_normal_hold_mib"],
                          k["stalled_zil_normal_after_release_mib"]), ("0.0", "1.0", "0.5"))
        # 4 MiB in 3 regions of 4 MiB (the ring's, 10 and 12): 12 MiB of
        # regions over 2 MiB dirty, over 4 MiB exact.
        self.assertEqual((k["stalled_regions_mib"], k["stalled_regions_over_ndirty"],
                          k["stalled_regions_over_exact"]), ("12", "6.00", "3.00"))
        self.assertEqual((k["before_trace_over_ndirty_p50"], k["before_gap_mib"], k["before_zil_normal_mib"],
                          k["before_residual_mib"]), ("1.50", "2.0", "2.0", "0.0"))
        self.assertEqual(k["zil_normal_hold_mib"], "1.0")
        # 37 and 38 have three regions each: the first is the largest.
        self.assertEqual(k["largest_txg"], "37")
        rows = list(m.cost_rows(self.joined()))
        self.assertEqual(rows[2].split("\t")[3:9], ["38", "4.00", "2.00", "9.00", "1.50", "0.50"])

    def test_no_group_open_at_the_hold(self):
        k = kv(m.cost_summary(self.joined(), self.zils(), 1100.0, 1200.0))
        self.assertEqual(k["stalled_txg"], "-")

    def test_counters(self):
        z = self.zils()
        self.assertIsNone(m.counter_at(z, m.ZIL_NORMAL, 1000.0))
        self.assertIsNone(m.counter_at(z, m.ZIL_NORMAL, 1021.0))
        self.assertAlmostEqual(m.counter_at(z, m.ZIL_NORMAL, 1000.95), MIB, places=3)
        self.assertIsNone(m.counter_at(z, "nothing", 1001.0))
        self.assertIsNone(m.counter_delta(z, m.ZIL_NORMAL, 990.0, 1001.0))

    def test_the_timeline_zil_sections_stand_in(self):
        text = (sample(1000, "zil", "1 1 0x01\nname type data\nzil_itx_metaslab_normal_bytes 4 0\n")
                + sample(1010, "zil", "1 1 0x01\nname type data\nzil_itx_metaslab_normal_bytes 4 %d\n" % MIB))
        z = m.zil_from_timeline(text)
        self.assertEqual(m.counter_delta(z, m.ZIL_NORMAL, 1000, 1005), MIB / 2)

    def test_the_command_line(self):
        d = tempfile.mkdtemp()
        tr, tl, zf, out = (os.path.join(d, x) for x in ("bio.trace", "tl.txt", "zil.txt", "cost.tsv"))
        write(tr, "".join(self.trace()))
        write(tl, self.timeline())
        write(zf, zil_line(1000.0, 0) + zil_line(1031.0, 4 * MIB))
        r = subprocess.run([sys.executable, os.path.join(HERE, "m38a_probe.py"), "cost", tr, tl, zf,
                            "1005", "1020", out], capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        k = dict(l.split("\t", 1) for l in r.stdout.splitlines())
        self.assertEqual((k["cost_stalled_txg"], k["cost_joined"]), ("38", "2 of 2 groups"))
        with open(out) as f:
            self.assertEqual(len(f.read().splitlines()), 3)


class ZilSamplerTests(unittest.TestCase):
    def test_lines_until_the_stopfile(self):
        d = tempfile.mkdtemp()
        kstat, out, stop = (os.path.join(d, x) for x in ("zil", "zil.txt", "stop"))
        write(kstat, "23 1 0x01 21 5712 1 2\nname type data\nzil_commit_count 4 7\n"
                     "zil_itx_metaslab_normal_bytes 4 4096\n")
        ticks = []

        def sleep(_s):
            ticks.append(1)
            if len(ticks) == 3:
                write(stop, "")
        n = m.zil_sampler(kstat, out, stop, clock=lambda: 1000.0 + len(ticks), sleep=sleep)
        self.assertEqual(n, 3)
        with open(out) as f:
            z = m.zil_samples(f)
        self.assertEqual([t for t, _ in z], [1000.0, 1001.0, 1002.0])
        self.assertEqual(z[0][1], {"zil_commit_count": 7, "zil_itx_metaslab_normal_bytes": 4096})


READER_STACK = ("[<0>] folio_wait_bit_common+0x13c/0x350\n[<0>] filemap_read+0x2f0/0x3a0\n"
                "[<0>] zpl_iter_read+0xa1/0x120 [zfs]\n[<0>] vfs_read+0x25a/0x380\n")


class WatchReaderTests(unittest.TestCase):
    def proc(self, state="D"):
        d = tempfile.mkdtemp()
        base = os.path.join(d, "900")
        write(os.path.join(base, "stat"), "900 (python3) %s 1 1 1 0 -1\n" % state)
        write(os.path.join(base, "task", "900", "stat"), "900 (python3) %s 1 1 1 0 -1\n" % state)
        write(os.path.join(base, "task", "900", "wchan"), "folio_wait_bit_common")
        write(os.path.join(base, "task", "900", "stack"), READER_STACK)
        write(os.path.join(base, "cmdline"), "python3\0m38a_probe.py\0reader\0")
        # Another task in D: the scrub's.
        write(os.path.join(d, "950", "stat"), "950 (zpool) D 1 1 1 0 -1\n")
        write(os.path.join(d, "950", "wchan"), "txg_wait_synced")
        write(os.path.join(d, "950", "stack"), "[<0>] txg_wait_synced+0x1/0x2 [zfs]\n")
        return d

    def test_frames(self):
        self.assertEqual(m.frames(READER_STACK, 3), "folio_wait_bit_common<filemap_read<zpl_iter_read")
        self.assertEqual(m.frames(None), "-")

    def test_a_stall_is_written_once_and_again_every_period(self):
        proc = self.proc()
        d = tempfile.mkdtemp()
        log, stop, out = os.path.join(d, "reads.tsv"), os.path.join(d, "stop"), os.path.join(d, "watch")
        write(log, "1.0\t0.001\t0\n")
        os.utime(log, (1000.0, 1000.0))
        now = [1000.0]

        def sleep(s):
            now[0] += s
            if now[0] >= 1080.0:
                write(stop, "")
        n = m.watch_reader(proc, 900, log, stop, out, stall_s=2.0, every_s=30.0, tick=1.0,
                           clock=lambda: now[0], sleep=sleep)
        # At 1002, 1032 and 1062.
        self.assertEqual(n, 3)
        with open(os.path.join(out, "reader-watch.tsv")) as f:
            rows = [l.rstrip("\n").split("\t") for l in f]
        self.assertEqual([r[0] for r in rows], ["1002.000", "1032.000", "1062.000"])
        self.assertEqual(rows[0][2:6], ["2.0", "D", "folio_wait_bit_common",
                                        "folio_wait_bit_common<filemap_read<zpl_iter_read<vfs_read"])
        self.assertEqual(rows[0][6], "zpool:950@txg_wait_synced")
        with open(os.path.join(out, "reader-stall-01.txt")) as f:
            text = f.read()
        self.assertIn("reader task 900 (python3) state D wchan folio_wait_bit_common", text)
        self.assertIn("zpl_iter_read", text)
        self.assertIn("txg_wait_synced+0x1", text)
        with open(os.path.join(out, "reader-watch.tsv")) as f:
            lines = f.readlines()
        k = kv(m.readerwatch(lines, 990.0, 1100.0))
        self.assertEqual(k["reader_stalls"], "1")
        self.assertEqual(k["reader_stall_longest_seen_s"], "62.0")
        self.assertTrue(k["reader_stall_first"].startswith(
            "began 10.0 s into the hold, seen for 62 s (3 snapshots): state D, wchan folio_wait_bit_common"),
            k["reader_stall_first"])
        # A stall that began outside the window is not one of it.
        self.assertEqual(kv(m.readerwatch(lines, 1001.0, 1100.0))["reader_stalls"], "0")
        # The control of the watcher: a held read it saw is caught.
        ok, why = m.pin_nostall(k)
        self.assertFalse(ok)
        self.assertIn("stalls the watcher saw: 1 (began 10.0 s into the hold", why)
        self.assertTrue(m.pin_nostall({"reader_stalls": "0"})[0])
        self.assertEqual(m.pin_nostall({}), (False, "no measurement: reader_stalls (missing)"))

    def test_a_reader_that_keeps_reading_is_not_written(self):
        proc = self.proc(state="S")
        d = tempfile.mkdtemp()
        log, stop, out = os.path.join(d, "reads.tsv"), os.path.join(d, "stop"), os.path.join(d, "watch")
        write(log, "")
        now = [1000.0]

        def sleep(s):
            now[0] += s
            os.utime(log, (now[0], now[0]))
            if now[0] >= 1010.0:
                write(stop, "")
        os.utime(log, (now[0], now[0]))
        self.assertEqual(m.watch_reader(proc, 900, log, stop, out, tick=1.0, clock=lambda: now[0], sleep=sleep), 0)

    def test_a_reader_that_is_gone_ends_the_watch(self):
        d = tempfile.mkdtemp()
        self.assertEqual(m.watch_reader(d, 900, os.path.join(d, "x"), os.path.join(d, "stop"),
                                        os.path.join(d, "w"), sleep=lambda s: None), 0)


if __name__ == "__main__":
    unittest.main()
