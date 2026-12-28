#!/usr/bin/env python3
"""Judge the trials of clear-trigger.sh: does `zpool clear` hang?

  clear_trigger_check.py trial FACTS      one word for one trial
  clear_trigger_check.py module FACTS     exit 0 if the loaded module is the one asked for
  clear_trigger_check.py source TXG_C     what txg_sync does while suspended: bare, waits, unknown
  clear_trigger_check.py undo TXG_C       take the fix out of the source, in place
  clear_trigger_check.py jobs DIR JOBS TRIALS BUILD...
                                          the counts for each build and the verdict

The word of a trial, from its facts (key, tab, value):

  RESUMED  the pool suspended, the clear returned 0, the pool is ONLINE
           and a write with fsync completed
  HANG     the clear ran out of its limit, and at that moment a txg_sync
           thread used the CPU all the time while z_null_int waited in
           zio_suspend: openzfs/zfs#19512 and nothing else
  OTHER    the clear ran out, or returned, and the pool did not come
           back, without those two signs: a failure that is not the one
           asked about, never counted as it
  ERROR    the rig did not do its part (the pool did not suspend, the
           device did not come back, a fact is missing): no trial

`jobs` reads DIR/BUILD-N/, one directory a job, and exits 0 when the
unfixed builds hang (so that the trigger shows something) and the fixed
ones never do, 1 when that is not so, 2 when a trial or a job is an
error or is missing.
"""
import os
import re
import sys

# The builds, and whether each has the fix of openzfs/zfs#19815.
FIXED = {"ubuntu": False, "2.4.4": False, "2.4.5-unfixed": False, "2.4.5": True}
BARE = re.compile(r"if \(spa_suspended\(spa\)\)\s*\{?\s*continue;")
# The fix as 2.4.5 has it: a timed wait, which lets go of tx_sync_lock.
WAITS = re.compile(r"if \(spa_suspended\(spa\) && !tx->tx_exiting\) \{\s*"
                   r"txg_thread_wait\(tx, &cpr, &tx->tx_sync_more_cv, hz\);\s*continue;\s*\}")
SPIN = 0.8        # of the ticks: a thread that spins uses about all
REPRODUCES = 0.8  # of the first trials of an unfixed build have to hang


def facts(path):
    """The facts of one file; the last value of a key counts."""
    out = {}
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            key, tab, value = line.rstrip("\n").partition("\t")
            if tab:
                out[key] = value
    return out


def spins(line):
    """Does a txg_sync thread spin, by a line of zfs_spin_say? None when unread."""
    threads = re.findall(r"\b\d+ (\d+) of (\d+) ticks", line)
    if not line.startswith("txg_sync threads' CPU time:") or not threads:
        return None
    return any(int(all_) > 0 and int(used) >= SPIN * int(all_) for used, all_ in threads)


def null_int_waits(line):
    """Is a z_null_int thread among the tasks waiting in zio_suspend?"""
    return bool(re.search(r"; tasks waiting in zio_suspend: (.*, )?z_null_int \d+", line))


def word(f):
    """(word, why) of one trial."""
    if "error" in f:
        return "ERROR", f["error"]
    if f.get("state_when_failing") != "SUSPENDED":
        return "ERROR", "the pool did not suspend"
    if spins(f.get("spin_before_clear", "")) is None:
        return "ERROR", "txg_sync was not measured before the clear"
    if f.get("device_back") != "ok":
        return "ERROR", "the device did not come back"
    rc = f.get("clear_rc", "")
    if rc not in ("0", "1", "2", "124"):
        # 125 is lim's own: the clear was never given.
        return "ERROR", "the clear did not run: status '%s'" % rc
    if rc == "124":
        line = f.get("spin_after_clear", "")
        spin = spins(line)
        if spin is None:
            return "ERROR", "the clear ran out and txg_sync was not measured"
        if spin and null_int_waits(line):
            return "HANG", "txg_sync spins and z_null_int waits in zio_suspend"
        return "OTHER", "the clear ran out without the signs of #19512: " + line
    if f.get("state_after_clear", "") in ("", "unknown") or not f.get("write_after_clear"):
        return "ERROR", "the pool was not looked at after the clear, or could not be"
    if rc == "0" and f.get("state_after_clear") == "ONLINE" and f.get("write_after_clear") == "ok":
        return "RESUMED", ""
    return "OTHER", "clear rc %s, pool %s, write %s" % (
        rc, f.get("state_after_clear", "?"), f.get("write_after_clear", "?"))


def source_word(text):
    """What txg_sync_thread() does when it finds the pool suspended."""
    m = re.search(r"^txg_sync_thread\(.*?^}", text, re.S | re.M)
    if not m:
        return "unknown"
    body = re.sub(r"/\*.*?\*/", " ", m.group(0), flags=re.S)
    found = {w for w, r in (("bare", BARE), ("waits", WAITS)) if r.search(body)}
    return found.pop() if len(found) == 1 else "unknown"


def undo(text):
    """The source with the fix put back to the bare continue; None if it is not there once."""
    text, n = WAITS.subn("if (spa_suspended(spa))\n\t\t\tcontinue;", text)
    return text if n == 1 and source_word(text) == "bare" else None


def module_fault(f):
    """Why the loaded module is not the build asked for, or ''."""
    build = f.get("build", "")
    if build not in FIXED:
        return "no such build: '%s'" % build
    if "error" in f:
        return f["error"]
    version, src = f.get("loaded_module_version", ""), f.get("loaded_module_srcversion", "")
    if not version or not src:
        return "the kernel shows no version of the loaded module"
    if build == "ubuntu":
        if src != f.get("ubuntu_module_srcversion"):
            return "the loaded module is not Ubuntu's"
        return "" if version.startswith("2.4.1-") else "Ubuntu's module is %s, not 2.4.1" % version
    if not version.startswith(build.removesuffix("-unfixed") + "-"):
        return "the loaded module is %s, not %s" % (version, build)
    if src != f.get("built_module_srcversion"):
        return "the loaded module's source version is %s, the built one's %s" % (src, f.get("built_module_srcversion"))
    if src == f.get("ubuntu_module_srcversion"):
        return "the loaded module has the source version of Ubuntu's"
    want = "waits" if FIXED[build] else "bare"
    if f.get("source_when_suspended") != want:
        return "while suspended the source's txg_sync is '%s', not '%s'" % (f.get("source_when_suspended"), want)
    return ""


def binom_lower(k, n, alpha=0.05):
    """The one-sided lower limit (1 - alpha) of a rate seen k times in n."""
    if k == 0:
        return 0.0
    lo, hi = 0.0, 1.0
    for _ in range(60):
        p = (lo + hi) / 2
        term, tail = (1 - p) ** n, 0.0   # P(X = 0), then P(X >= k)
        for i in range(n + 1):
            if i >= k:
                tail += term
            if i < n:
                term = term * (n - i) / (i + 1) * p / (1 - p) if p < 1 else 0.0
        if tail < alpha:
            lo = p
        else:
            hi = p
    return lo


def job(path):
    """(trials' words in order, faults, trials that span before the clear, module facts)."""
    faults, words, spun = [], [], 0
    try:
        mod = facts(os.path.join(path, "module.tsv"))
        machine = facts(os.path.join(path, "machine.tsv"))
    except OSError as e:
        return [], ["no trial: %s" % e], 0, {}
    fault = module_fault(mod)
    if fault:
        faults.append(fault)
    elif machine.get("module_srcversion_at_trials") != mod.get("loaded_module_srcversion"):
        faults.append("the module at the trials is not the one that was loaded")
    elif "error" in machine:
        faults.append(machine["error"])
    elif machine.get("zed") not in ("inactive", "failed"):
        faults.append("zed, which acts on a failed device by itself, was '%s'" % machine.get("zed"))
    n = 1
    while os.path.exists(os.path.join(path, "trial-%d.tsv" % n)):
        f = facts(os.path.join(path, "trial-%d.tsv" % n))
        w, why = word(f)
        words.append(w)
        if w == "ERROR":
            faults.append("trial %d: %s" % (n, why))
        elif w == "OTHER":
            faults.append("trial %d, not a rig error: %s" % (n, why))
        spun += w != "ERROR" and bool(spins(f["spin_before_clear"]))
        n += 1
    mod["kernel"] = machine.get("kernel", "?")
    return words, faults, spun, mod


def judge(root, jobs, trials, builds):
    """(exit status, the summary's lines)."""
    lines = ["| build | module | hangs in the first trial | hangs in all trials | txg_sync span before the clear | other failures | errors |",
             "|---|---|---|---|---|---|---|"]
    said, detail, status, lower = [], [], 0, []

    def worse(s):
        nonlocal status
        status = max(status, s)

    for build in builds:
        first, every, errors, spun, versions, kernels = [], [], 0, 0, set(), set()
        for n in range(1, jobs + 1):
            words, faults, s, mod = job(os.path.join(root, "%s-%d" % (build, n)))
            if mod and mod.get("build") != build:
                faults.append("the job ran the build '%s'" % mod.get("build"))
            stopped = bool(words) and words[-1] != "RESUMED"
            if not words or (len(words) != trials and not stopped):
                faults.append("%d of %d trials ran" % (len(words), trials))
            bad = [x for x in faults if "not a rig error" not in x]
            detail += ["- %s, job %d: %s" % (build, n, x) for x in faults]
            if bad:
                errors += len(bad)
                worse(2)
            if [x for x in bad if not x.startswith("trial ")]:
                continue  # which module it was is not known: nothing is counted
            words = [w for w in words if w != "ERROR"]
            first += words[:1]
            every += words
            spun += s
            versions.add("%s (%s)" % (mod.get("loaded_module_version"), mod.get("loaded_module_srcversion")))
            kernels.add(mod["kernel"])
        hangs, other = every.count("HANG"), every.count("OTHER")
        lines.append("| %s | %s, kernel %s | %d of %d | %d of %d | %d of %d | %d | %d |" % (
            build, ", ".join(sorted(versions)) or "?", ", ".join(sorted(kernels)) or "?",
            first.count("HANG"), len(first), hangs, len(every), spun, len(every), other, errors))
        if FIXED[build]:
            if hangs or other:
                said.append("FAIL: the fixed build %s hung %d times and failed otherwise %d times in %d trials." % (build, hangs, other, len(every)))
                worse(1)
            else:
                said.append("%s: no hang in %d trials." % (build, len(every)))
        else:
            ok = bool(first) and first.count("HANG") >= REPRODUCES * len(first)
            if ok:
                low = binom_lower(first.count("HANG"), len(first))
                lower.append(low)
                said.append("%s: the trigger hangs it (at least %.0f%% of trials at 95%% confidence)." % (build, 100 * low))
            else:
                said.append("FAIL: the unfixed build %s hung in %d of %d first trials: the trigger does not show the hang, and a build that did not hang shows nothing." % (build, first.count("HANG"), len(first)))
                worse(1)
    if not any(not FIXED[b] for b in builds):
        said.append("No unfixed build ran: a build that did not hang shows nothing.")
        worse(1)
    if status == 2:
        said.append("Errors of the rig: no verdict.")
    elif status == 0 and any(FIXED[b] for b in builds):
        said.append("PASS: the unfixed builds hang and the fixed ones do not.")
    return status, lines + [""] + said + ([""] + detail if detail else [])


def main(argv):
    if len(argv) == 3 and argv[1] == "trial":
        w, why = word(facts(argv[2]))
        print(w)
        if why:
            print(why, file=sys.stderr)
        return 0
    if len(argv) == 3 and argv[1] == "module":
        why = module_fault(facts(argv[2]))
        print(why or "the loaded module is the one asked for")
        return 2 if why else 0
    if len(argv) == 3 and argv[1] == "source":
        with open(argv[2], encoding="utf-8") as f:
            print(source_word(f.read()))
        return 0
    if len(argv) == 3 and argv[1] == "undo":
        with open(argv[2], encoding="utf-8") as f:
            text = undo(f.read())
        if text is None:
            print("the fix is not in %s as 2.4.5 has it" % argv[2], file=sys.stderr)
            return 2
        with open(argv[2], "w", encoding="utf-8") as f:
            f.write(text)
        return 0
    if len(argv) >= 6 and argv[1] == "jobs" and set(argv[5:]) <= set(FIXED):
        status, lines = judge(argv[2], int(argv[3]), int(argv[4]), argv[5:])
        print("\n".join(lines))
        return status
    print(__doc__, file=sys.stderr)
    return 64


if __name__ == "__main__":
    sys.exit(main(sys.argv))
