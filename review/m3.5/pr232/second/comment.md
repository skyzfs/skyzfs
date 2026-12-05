## Second look, head 39c60f7 (base zfs-topology 33a782d)

**B1, B2 and B3 are fixed, and D4, D5 and D6 are dealt with. Nothing blocks the merge.** The head is still 39c60f7 as I post this; every check run on it has finished and passed (06:58 UTC for the last), except two push runs of the reguid and restore rigs that the pull-request runs replaced (cancelled at 06:16) and the replay job "log reader and planning", whose first attempt failed on `test_group_left_counts_a_live_group_and_not_zombies` (`[2190] != []`) and passed on the rerun. That is the race the author's unpushed commit fixes; check CI on the head that carries it.

### What I read in the runs

**Restore rig, run 47487938088** (26.04 and 26.04-arm). Both built the tool from the checkout (merge commit 9b81fef), so the agent is judged against the current tool. Every line is what its table expects:
- `rec_c_tool` ok: 228 threads each for restore and browse, on both images. `ctl_c_tool` CAUGHT, with the open planted in a spawned thread (not the root).
- `d_bar_restore`: "has mode 0750: no group or other bit may be set"; `d_bar_browse`: "has mode 0777, and is not sticky: another user can write in it". The real stderr matches `private_refusals` (system.rs:677 and 713) word for word, so a refusal for any other reason now fails.
- `premise_pause_points` ok (29 pauses), `d_head_unplaced` ok, the hl/c fact reads "a dangling symbolic link".

**Reguid rig, run 47487938115** (512 and 4096 byte sectors, 26.04 only). `premise_strace_follows` ok (228 tids, none without a file). `launch_isolation` ok: all five capability sets 0, NoNewPrivs 1, opens 0, pid 1 ppid 0, uid and gid 65533, no groups, fds 0 to 2 only, empty environment, pdeathsig 9, `lo` down, IPC queue absent. `ctl_isolation` CAUGHT on caps, env, fds, gid, groups, ipc, netifs, nnp, opens, pdeathsig, pid, root, uid, and its probe shows fd 3 (so the descriptor really is passed). `launcher_tests` ok: "4 of the file's 4 passed", rc 0.

### What I checked myself

- **B1.** I re-ran the PR's judge on the run's own traces. The tree has 228 threads, none spawned without a file. My old plant (an open of `/dev/ublkb0` in the first, a middle and the last spawned thread, and an fd-only `<block 259:0>`) now FAILS. Deleting a thread's file, or stripping the `/* N in strace's PID NS */` comments (an strace without the translation), gives ERROR ("227 with no file"). A judge with no exec, with only the root thread, or where only the root opened `/dev/clone` is ERROR.
- **B3.** The words hold the whole reason; dropping the agent's bar check would make the course FAIL on the kernel.
- **Planted faults**, one at a time, each file restored after: 34 killed (spawned on group(1) only; the premises removed; the control not planting, planting in the root or not put; strace without the translation; only CapEff judged; Inh or Amb ignored; the IPC check removed; fds, groups, netifs and pid loosened; launcher_tests count or rc unchecked or not called; the bar words dropped, matched as a prefix, or allowed more than once; the wrong top directory in `bar_words`).
- **Survived:** `want < 1` removed (0 counted and 0 run); the heads link made absolute again; the rig not handing fd 3 to the launcher; `ipc-make` removed (the kernel's ctl_isolation catches that one); main's `bar_words` call loosened or given the other label (the kernel catches the second).
- **The probe** compiles clean with the workflow's flags and strict gcc/clang flags (one `-Wshadow` at reguid_probe.c:218); gcc ASan/UBSan and `-fanalyzer` are clean; under `setpriv --inh-caps/--ambient-caps +kill,+net_raw` it prints CapInh and CapAmb as 0x2020. shellcheck is clean on the three scripts.
- **D4, D5.** `tool_ref` defaults to the checkout in both rigs. The restore rig's paths now include `contrib/skyzfs-reguid/**`, `crates/skyzfs-nvlist/**`, `bound-record.sh` and `clone-record.sh`; I checked them against `cargo tree -e normal` of skyzfs-agent, skyzfsd, skyzfs-nodeb and skyzfs-reguid-launch, and the set is complete.

### Defects (none blocks the merge)

1. **A premise ERROR hides an open that was found** (`restore_check.py:1820` to `1828`). `tool_line` returns ERROR on the files premise or the clone-opener premise before it looks for opens. Scenario: one spawned thread has no file and another opens `/dev/ublkb0`: rec_c_tool ERROR, exit 2, "the rig's own error", though `Report` says a verdict should win. Certain; reproduced on the real trace. The same pattern is in `probe()` (`reguid_check.py:567`): one "failed" probe line returns before any `bad` item is judged, so a capability leak shows as ERROR.
2. **ctl_c_tool's worst-of puts ERROR first** (`restore_check.py:2057`). If one run's plant is missed (FAILED) and the other run's control ERRORs, the line is ERROR and a real miss reads as exit 2. Certain; minor.
3. **No kernel control for CapInh and CapAmb.** On the host neg-probe shows both as 0, so `caps` is caught through Bnd, Prm and Eff only; the per-set reading is shown by unit tests alone. The probe code is right (my setpriv run). Fix: run neg-probe under `setpriv --inh-caps +kill --ambient-caps +kill` and judge each set as its own item.

### Suggestions

- **arm64 and 24.04 never run launch_isolation or launcher_tests**, at any head; the pull-request matrix is `["ubuntu-26.04"]` (workflow line 96). Design §5.4 asks that the arm64 build pass: dispatch the default four images before merging, or add 26.04-arm to the matrix. This one is for the lead.
- The reguid rig's pull-request paths (workflow lines 36 to 47) leave out `Cargo.lock`, `Cargo.toml` and `rust-toolchain.toml`: a rustix or libc bump changes the launcher without re-running its isolation lines.
- Unit-test gaps: a count of 0 with "0 passed"; main's BARS wiring (`restore_check.py:2095`); an assertion that the rig hands fd 3 to the launcher (`reguid-rig.sh:292`).
- `head_judge` (`restore_check.py:1487`) does not check why each member was left unplaced; pinning "a dangling symbolic link" and "not a directory" would make the relative link of 048e6e7 testable.
- Wording: the comment at `restore_check.py:1106` (and the author's answer) says a step that ran without its fact is FAILED; the code makes it ERROR through `premise_pause_points` (line 1300). The summaries do not say that ctl_c_tool is a plant in a real trace and not a kernel control, or that ctl_isolation only shows the probe and judge can see each item.
- Small: the probe scans descriptors below 1024 only (`reguid_probe.c:179`); `launcher_tests` reads a hang as ERROR where the control rig treats it as a verdict.

### What the kernel now shows, and what it does not

Shown by the probe from inside: root nodev and nosuid; all capability sets empty; no_new_privs; PID, network and IPC namespaces; 65533 three times, no groups; fds 0 to 2 only; empty environment; pdeathsig 9. Shown by `launcher_tests` (root): refusals of uid 0, gid 0, 65534 and a held uid; non-pipe standard descriptors refused; the tool ending when its launcher is killed; file ownership; an inherited `/` fd closed; inheritable caps and a supplementary group dropped. **Not shown on a kernel:** 65535, 4294967295 and nobody-by-name (unit tests only), the tmpfs size limit, Inh/Amb in a control, and any of it on arm64 or 24.04.

---
_Generated by [Claude Code](https://claude.ai/code)_
