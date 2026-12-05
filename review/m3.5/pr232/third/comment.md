## Third look, head 2024e4e (base zfs-topology 33a782d)

**Nothing blocks the merge, and what I was asked to judge is fixed. I am not saying "can merge" yet: many jobs on this head were still running at 07:39 UTC (listed below).** The head was 2024e4e when I posted.

### What was asked

1. **A leak or open found now wins over a premise failure or a missing line.** `tool_line` (`restore_check.py:1806` to `1841`) looks for opens before it judges the premises, and names a failed premise next to the open. I re-ran my old scenario on real traces (amd64 from run 47487938088, arm64 from this head, 228 threads each, restore and browse): one thread's file deleted plus another thread opening `/dev/ublkb0`, with three different pairs: FAILED; a deleted file plus an open seen only through an fd: FAILED; every `/dev/clone` open stripped plus an open: FAILED. A premise failure with no open still ERROR. `probe()` and `isolation()` (`reguid_check.py:521` to `613`, `1154` to `1164`) judge every line that was read: `netifs failed:` plus CapAmb 0x20, `uid failed` plus a CapEff leak, capget failed plus a CapBnd leak: all FAILED; a failed line alone, a missing ipc line, exit 1 with every line fine, or empty output with exit 124: ERROR.
2. **`control_worst`** (`restore_check.py:1871`): FAILED, then ERROR (also for an empty list), then CAUGHT. `test_control_worst` kills both plants (ERROR first; empty list as CAUGHT).
3. **The setpriv control.** `reguid-rig.sh:297` runs the control probe under `setpriv --inh-caps +kill --ambient-caps +kill`; in all 12 kernel jobs `neg-probe.txt` shows CapInh and CapAmb as 0x20 and fd 3 as a directory. The five capability sets are separate entries in `CTL_ISOLATION`, and `ctl_isolation` is CAUGHT on CapAmb CapBnd CapEff CapInh CapPrm env fds gid groups ipc netifs nnp opens pdeathsig pid root uid on every image. A control without the inheritable or the ambient set reads MISSED. If setpriv is missing (127) or refuses (1) the line is ERROR, never a false CAUGHT (`pipefail` is set at line 67).
4. **`launcher_tests`:** exit 124 after a `running N tests` line is FAILED; during the build, ERROR. The build took 4 to 8 s and the tests under 0.25 s, so the 900 s limit is comfortable.

36 faults planted one at a time (each matched exactly once, tree clean after): the ones aimed at these four items are killed (premise before opens in three variants; the early return in `probe` put back; ERROR winning over `bad`; the bracket note dropped; a missing line read as a leak, per item; each set ignored, folded into one item, or setpriv removed or given `--inh-caps` only; the 124 branch removed).

### Defects (none blocks)

1. **A crashed test binary is still ERROR** (`reguid_check.py:1120`). If the launcher test binary dies after its tests began without a result line (cargo's "process didn't exit successfully (signal: 11)" with exit 101, or 137), the line is ERROR (exit 2), where the control rig reads any non-zero end of its kernel test binary as FAIL (`control-rig.sh:315`). Changing `rc == 124` to `rc != 0` survives the tests. Certain; low impact.
2. **Two docstrings are out of date** (`reguid_check.py`, module docstring near lines 64 and 75): `launch_isolation` still says a missing line is ERROR without saying that a leak another line shows is FAILED; `launcher_tests` says "ERROR when they did not build or run" without the hang; the hang message says "within the workflow's 900 s", which covers the build too.

### Suggestions

- **Wiring in `main` is unpinned:** putting the old inline expression back for `ctl_c_tool` (`restore_check.py:2077`), or swapping ERROR and FAILED in `rec_c_tool`'s worst-of across the two runs (line 2072), survives the tests. The code is right; factor out the aggregation as `control_worst` was, or test it.
- **`head_judge` (not pinning the reasons) is reasonable.** One gap it leaves: for hf/c and hl/c two guards write the same `browse_unplaced` fact, the resolver ("cannot resolve", `system.rs:1444`) and `create_dir_all` in `mount_read_only` ("no place at", `system.rs:1449`); `mkdir` on a dangling link or a file fails with EEXIST, so if the resolver regressed, `d_head_unplaced` would still read ok. Nothing unsafe either way (nothing mounted, run not ended). A pin on the agent's own "cannot resolve" would show which guard acted.

### Nothing else regressed

Unit tests at the head pass (reguid 123, restore 97, replay 69, `test_restore_record.sh`; `python3 -I`; flake8 F checks clean). The probe builds clean with the workflow's flags and with `-Wshadow -Wconversion` (gcc) and `-Wshadow` (clang); its descriptor scan sees an fd 3500 left above a lowered soft limit. The replay race fix (beed534) still checks that zombies are excluded; "log reader and planning" passed. The restore rig's 68 lines have the same keys and verdicts as before.

### The runs

- **Reguid rig, pull-request run 47493926613** (26.04 and 26.04-arm, 512 and 4096 bytes), and **dispatch run 47493922355** (24.04, 24.04-arm, 26.04, 26.04-arm, two sector sizes each): every job "every line holds (exit 0)": 25 ok, 3 CAUGHT (`ctl_strace`, `ctl_probe`, `ctl_isolation`), 5 INFO; `launch_isolation` ok with all five sets empty and fds 0 to 2 only; `launcher_tests` "4 of the file's 4 passed"; `premise_strace_follows` 228 tids, none without a file. **So the isolation lines and launcher tests have now run on 24.04 and on arm64**, which closes what I raised about them.
- **Restore rig, run 47493926371**, both images success (07:36:42, 07:37:20): 41 ok, 13 CAUGHT, 12 INFO, 2 NA; `rec_c_tool` ok (228 threads each), `ctl_c_tool` CAUGHT, `d_bar_*` and `d_head_unplaced` ok, `premise_pause_points` ok (29).
- **Still running or queued at 07:39 UTC:** the daemon rig (24.04 and 26.04 daemon and stand-in, 26.04-arm daemon), cut-rig "record and check" on four images, cache volume on 26.04, the replay jobs (the two layouts and "through skyzfsd", "write into a hole"), `test`, `unit-arm64`, coverage, and nine of the ten "the agent through skyzfsd" jobs (queued). No failures so far. The reguid push run was cancelled by hand, and the pull-request and dispatch runs cover it. These do not depend on this round's changes beyond the Python and shell files, but I will not call the head mergeable until they end green.

---
_Generated by [Claude Code](https://claude.ai/code)_
