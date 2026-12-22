# SkyZFS: guide for Claude sessions

This repository began as a snapshot of SkyNBD. It is now the home of
SkyZFS: OpenZFS on a block device served by a node-local Rust daemon,
with native clients on Linux, macOS and Windows as the goal.

Read these before changing anything:

- `docs/skyzfs-design.md`: architecture, roadmap, decisions. The current
  milestone and its exit criteria are in §9.
- `docs/skyzfs-impl-notes.md`: by milestone and work package, the design
  as built, what the rigs and the benchmark showed, and the review
  record. A section there carries the number of the design section it
  details, so "design §4.2, The states of a device" is found under
  "The ublk transport (design §4.2)".
- `docs/skynbd-postgres-study.md` §10: the measurements behind the design.
- `docs/fip-0001-verus.md` and `docs/fip-0001-phase<N>-notes.md`: the Verus
  trial (FIP-0001), its rules, and the state of each stage's tasks. Keep
  in the notes whatever must survive a sandbox restart.
- `CONTRIBUTING.md`: the test-first workflow and the ground rules
  (`cargo fmt`, `cargo clippy -D warnings`, no `unwrap()` outside tests,
  versioned formats). They apply to all new code.

## Layout

- `crates/skynbd-*`, `bins/skynbd*`: the existing engine, object formats,
  refs, NBD server and dm-thin agent. Kept. See design §3.1 for what
  changes.
- New code goes in crates named `skyzfs-*` and in `bins/skyzfsd`.
- `tests/bench/topology-bench.sh` and
  `.github/workflows/topology-bench.yml`: the I/O benchmark.

## Sessions and branches

Three long-lived sessions work on this project, and the lead starts a
reviewer subagent for each review. Each pushes only to its
own branch, and every work package reaches `main` through a pull
request. Until 2026-12-15 the integration branch was `zfs-topology`; it was
merged into `main` that day (skyzfs/skyzfs#290) and is kept only as history:
nobody pushes to it or opens a pull request into it any more.

| Session | Role | Branch |
|---|---|---|
| skyzfs lead | Plans work packages, merges pull requests, owns `docs/skyzfs-design.md` and `docs/skyzfs-impl-notes.md` | its own branch; `main` is the integration and release branch |
| skyzfs coding | Implements work packages | `skyzfs-coding` |
| skyzfs testing | CI, test rigs and benchmarks, and running them | `skyzfs-testing` |

- **Review is a subagent, not a session.** The lead starts a `reviewer`
  subagent once per pull request head (or per delta since the last
  verdict). It posts its findings on the pull request and sends the lead
  a digest; it does not change product code.
- The sessions may run on different models, and the user may change a
  session's model at any time (the lead runs on a mid-size model and
  consults a larger one only for tricky design items and decisions).
  Do not assume a peer words or judges as you do: a digest says what
  state something is in and links the evidence, and a claim is checked
  against the code or the run, whoever made it.
- The user may join any session and redirect it. The user's instructions
  take precedence over a work package. Tell the lead what changed.

## One pull request per work package

The user asked for this: a pull request is reviewed automatically by
Codex, and other people can take part.

1. **Start** from the tip of `origin/main`. If your last pull
   request has merged, restart your branch there:
   `git fetch origin main && git checkout -B <branch> origin/main`,
   then push with `--force-with-lease`. Never stack new work on merged
   history.
2. **Open the pull request yourself** when the work package is ready
   for review: your branch into `main`. The
   title starts with the work package id (`M1.1: ...`). The description
   follows `.github/pull_request_template.md`. GraphQL is not available
   in cloud sessions, so use the REST API:
   `gh api repos/skyzfs/skyzfs/pulls -f title=... -f head=<branch> -f base=main -F body=@file`.
   Then send the lead a digest with the link, the head and what you
   want judged in particular; the lead starts the reviewer.
3. **Review.** Codex reviews on its own. The reviewer posts its
   findings on the pull request itself, most severe first, says which
   ones block the merge, and sends the lead a digest, which the lead
   passes to the author as a pointer. The
   author answers every finding on the pull request, from whoever it
   comes: fix it with a new commit, or say why not; answer Codex on its
   thread and resolve what is settled (GraphQL is not available, so
   `gh api repos/skyzfs/skyzfs/pulls/N/ccr/review_threads` lists the
   threads and `gh api -X POST
   repos/skyzfs/skyzfs/pulls/N/ccr/comments/COMMENT_ID/resolve` resolves
   one; write the number and id literally, one call per thread; COMMENT_ID is one of the thread's `comment_ids`; never
   resolve a reviewer's open finding); then tell the lead, who
   starts the next review. Check a finding against the code before acting on it, a
   bot's above all. Do not force-push a branch that is under review.
4. **Merge.** When the review says it can merge, CI is green on the
   head and every blocking finding is settled, the author sends the lead
   a digest that says so. The lead reads the rigs' tables and merges,
   with a merge commit. The author does not merge their own pull
   request. A finding that needs a decision (the design, scope, what a
   criterion means) goes to the lead when it comes up, not at the end.
   `main`'s ruleset requires a pull request with every review thread
   resolved (no approvals) and the status check `changes` (the gate job of
   `ci.yml`, `coverage.yml` and `e2e.yml`, which passes on a
   documents-only pull request) on a head that is up to date with
   `main`; it forbids deletion and force-push, and
   only repository admins can bypass it. Nobody pushes to `main`
   directly. The repository is public.
5. **One open pull request per branch.** If the next work package must
   start before the last has merged, branch off as `<branch>-<package>`
   (for example `skyzfs-coding-m1.2`) and tell the lead if your session
   cannot push it.

The lead's own changes to the design document, the implementation
notes and this guide go to `main` by a pull request like any other; the
lead merges their own documents-only pull request once a design change
has been vetted (below).

**A design is vetted by review.** A change to `docs/skyzfs-design.md`, a
design note (`docs/skyzfs-m3-notes.md`) or a decision (§10.1) is sent to
a reviewer before anyone builds on it, as a digest with the commit
and the question to judge. The reviewer posts its findings in a
comment on the commit or in a pull request and says which ones block;
the lead answers each (change the text, or say why not) and starts a
new reviewer on what changed. A design decision that the user made is
recorded at once and vetted afterwards, and the findings go to the user
when they question the decision itself. Implementation notes that only
record what was built or measured are not vetted this way.

### Between sessions: digests and pointers

The pull request is the record. A message to another session points at
it and does not repeat it.

- **A digest is a few lines:** the pull request's link and head, what
  state it is in (opened, reviewed with or without blocking findings,
  answered, ready to merge, blocked), and what needs a decision from
  the one you write to. No pasted description, review or log; give the
  link to the comment or the run.
- **Who is told what.** The author tells the lead when there is
  something to look at, and the lead starts the reviewer and passes
  the verdict to the author. The lead gets a digest when a pull
  request opens, when a review has a
  blocking finding or a question of design, and when it is ready to
  merge. Measurements that the design rests on (a benchmark round, a
  rig's first run on something new) still go to the lead in full, as
  figures, since the lead writes them into the notes.
- **Do not subscribe to a pull request's events.** Every event wakes
  the session and makes it read its whole context again, and most
  events are a bot editing its status line. Wait for CI with a
  background loop on the head's runs, and read Codex's findings once
  when CI is done and once more before you say "ready to merge".
- The lead does not post for other sessions and does not copy findings
  (a pointer to the reviewer's comment is not a copy). If a session may not open pull requests or post on GitHub by its
  own standing instructions, it says so once and waits for the user.

The design was first opened for outside review as a documents-only pull
request into `main` (skyzfs/skyzfs#2, merged 2026-12-15). The documents
are now on `main` with the code, and the repository is public: a change
to `docs/skyzfs-design.md`, `docs/skyzfs-impl-notes.md` or
`docs/skynbd-postgres-study.md` goes in as any other, and the branch
`skyzfs-design-docs` is no longer synced.

## Easy to miss

- **No kernel features in cloud containers.** There is no ublk, ZFS,
  device-mapper or loop device here. Anything that needs one runs in
  GitHub Actions. Pure Rust builds and tests run locally.
- **The workspace needs three system packages to build**, two because
  of `skynbd-agent` and libclang because of the ublk binding
  (`skyzfs-ublk-sys`):
  `apt-get update && apt-get install -y --no-install-recommends libdevmapper-dev libudev-dev libclang-dev`.
- **Four cargo features hold code that the workspace's tests do not
  build.** Run clippy and the tests with each as well as plain.
  - `skyzfsd --features test-hooks`: the daemon's fault hooks (the rigs
    use that build).
  - `skyzfs-ublk-sys --features control-test-program`: the test program
    `skyzfs-ublk-control`, its parse tests and the binding's kernel
    tests. The kernel tests are ignored tests (root and the ublk
    driver); the control rig is the workflow that runs them.
  - `skyzfs-ublk-sys/refuse-fetch` (M1.3ah): the binding's path that
    sends its own first fetches, so a test can make the driver refuse
    one. The two features above enable it; the default daemon build
    carries none of it.
  - `skyzfs-agent-cli/test-hooks` (the program `skyzfs-agent`,
    M2.6c-3): the agent's test hooks (`--kill-at`, `--trace-points`,
    `--expiry-s`, `--assist-after-s`); a build without it refuses those
    options. The agent rig (M2.T5) uses that build. CI builds it (#156).
- **Run `rustup update stable` before the local gates.** CI installs the
  current stable toolchain, and a container's can be months older. A
  newer clippy has lints an older one does not, so "clean locally" on
  an old toolchain is not clean in CI.
- **CI coverage.** `ci.yml`, `coverage.yml` and `e2e.yml` run on `main`
  and on every pull request, whatever its base. `skyzfs-ci.yml` runs
  shellcheck, fmt, clippy and the workspace tests on the pushes those
  miss: a push to a `skyzfs-*` branch that has no pull request open.
  On a `skyzfs-*` branch a newer push
  cancels the run of the older one, and a cold build takes over ten
  minutes, so let a run finish before pushing again when you need it
  green.
  Since #199 the `changes` gate of `ci.yml`, `coverage.yml` and `e2e.yml`
  excludes `contrib/**` (a pull request that touches only the offline GUID
  tool starts no Rust job), `shellcheck` is its own job in `ci.yml` and
  runs on every pull request, and `scripts/ci/docs-only.sh` counts
  `contrib/` too.
- **Package mirrors.** Every job that installs packages calls
  `bash tests/lib/apt-fallback.sh` right after checkout; a new job that
  uses apt needs that step too. When a name of the runner image's Ubuntu
  mirrors does not resolve, the script replaces the mirror list by one
  mirror outside `ubuntu.com` (named in the script) and says so in the
  job's summary; otherwise it changes nothing, and it does nothing on a
  runner that is not GitHub-hosted. apt's signature checks are not
  touched. Since #186 the same script first sets aside each apt source
  file of the image whose every URI names a host outside Ubuntu's
  archive (`packages.microsoft.com` is one; the 2026-11-27 outage of
  that host failed a job's `apt-get update` although the Ubuntu mirrors
  answered): the file moves to `DIR.third-party`, the job's summary names
  it, and nothing is changed on a runner that is not GitHub-hosted. No
  job installs from such a source; a job that needs one says so and
  keeps it. `skyzfs-mirror-canary.yml` (dispatch only; input `force`
  takes the fallback path on a healthy day) tries it for real. A job
  that still fails on an unresolved name is an outage, not the change:
  report it and do not rerun blind. On an arm64 image the fallback is a
  mirror of `ubuntu-ports`. `ubuntu-24.04-arm` has no mirror list, so
  it has no fallback, and its job summary says "no fallback on this
  image": a failure on an unresolved name there is an outage.
- **arm64.** amd64 and arm64 are both supported (design goal 8). The
  job `unit-arm64` in `ci.yml` and `skyzfs-ci.yml` runs clippy and the
  tests natively on `ubuntu-26.04-arm`, plain and with each of the
  features above, on every pull request. The control rig and the daemon
  rig (the daemon only, not the stand-in) also run on `ubuntu-26.04-arm`
  on a pull request that triggers them. `ubuntu-24.04-arm`, the
  stand-in on arm64 and the replay rig on arm64 run by dispatch (the
  rigs' `images` inputs). The hosted arm64 images have
  4 KiB pages only: nothing here shows 16 KiB or 64 KiB pages on a real
  kernel.
- **The kernel probe.** `skyzfs-kernel-probe.yml` runs on a pull request
  that touches `tests/kernel/` or the workflow, and by dispatch. It
  fails when a property the design depends on does not hold on the
  runner (`pin_*` lines in its summary).
- **The replay rig.** `skyzfs-replay-rig.yml` runs on a pull request
  that touches `tests/kernel/`, `tests/lib/`, the workflow or the
  daemon's code (below), and by dispatch. It has two kernel jobs,
  one per pool layout, of about twenty and twenty-six minutes. It
  records a pool's writes and checks the pool at every record prefix,
  every copy of every reachable block at the first and last prefix of
  each transaction group, and what `fsync` promised. It also fails when
  a negative control's result differs from the table `EXPECTED` in
  `tests/kernel/replay_check.py`, in either direction: changing what the
  rig catches means changing that table on purpose. A newer push to a
  pull request cancels the older run. The dispatch input `discard`
  chooses whether a discarded range is zeroed or left as it was.
  The daemon has one store, the in-place store (the log store was
  removed in M1.3t), and since M1.T31 no rig and not the benchmark
  names a store; a current build has no `--store` at all
  (M1.3t-d), so any `--store` in `serve_args` is refused, as the rig's own error before
  any serve (M1.T34). A build from before M1.3t (a `daemon_ref` or
  `TB_SKYZFSD_REF`) defaults to the log store, so when its help offers
  `[--store` it is served with `--store in-place`, and the summary
  says so.
  Since M1.T14 the workflow also has the jobs "through skyzfsd", one
  per image (`tests/kernel/replay_daemon.py`): the cut is below the
  daemon, on the disk under its files, and each prefix is checked
  through a daemon started as after a reboot. A pull request that
  touches `tests/kernel/`, `tests/lib/` or the workflow runs both kinds
  of job; one that touches `crates/skyzfs-local/`, `crates/skyzfs-ublk/`,
  `crates/skyzfs-ublk-sys/`, `crates/skyzfs-control/`, `crates/skyzfs-fetch/`, `crates/skyzfs-keys/` or `bins/skyzfsd/` runs the daemon jobs.
  On a pull request they check the marks and every flush boundary,
  about twenty-five minutes a job. By dispatch, `server` chooses
  `reference` (the default), `daemon` or `both`, and `daemon_budget`
  `full` (the default: every record prefix with no time limit; 34
  and 39 minutes a job in its first run) or `pull-request`. The
  summary's line "Every record prefix: N of N" says whether a run
  shows design §9's criterion; only a full run that checked N of N
  and ended with exit 0 does. Exit 1 is a verdict against the daemon,
  exit 2 the rig's own error. The jobs "write into a hole" (M1.T27,
  `tests/kernel/hole-rig.sh`) run wherever the daemon jobs run, and
  alone by dispatch with `server: hole`: direct writes into blocks the
  image never held, on ext4 and XFS, on a sparse, a preallocated and a
  written-through (`create --zero-fill`) image. Every checked prefix
  must be as design §4.1 allows, the control `withheld` must be
  caught, and on a written-through image the count of prefixes with
  the data on the disk and zeros in the file must be 0; the other
  counts are measurements. The input `daemon_ref` builds the daemon of
  the daemon and hole jobs from another commit.
- **The daemon rig.** `skyzfs-daemon-rig.yml` runs on a pull request
  that touches `tests/kernel/`, `tests/lib/`, `bins/skyzfsd/`,
  `bins/skyzfs-blkcheck/`, `crates/skyzfs-ublk/`,
  `crates/skyzfs-ublk-sys/`, `crates/skyzfs-local/`, `crates/skyzfs-blk/`,
  `crates/skyzfs-control/`, `crates/skyzfs-fetch/`, `crates/skyzfs-keys/`, `Cargo.lock`, `Cargo.toml` or `rust-toolchain.toml`,
  and by dispatch. It drives a server through the kernel and ZFS on Ubuntu 24.04 and
  26.04: parameters, overlapping writes, `kill -9` under load, a start
  that is refused, a device that waits 300 s for a server, the
  conformance suite through the block device, a failed volume, a held
  request. **A pull request runs it on `skyzfsd`** (built with its test
  hooks), about thirty-five minutes per image. One that changes
  `tests/kernel/`, `tests/lib/` or the workflow also runs it on the
  stand-in (`tests/kernel/skyzfsd-ref.sh`, about thirty-three minutes),
  which is what shows that the rig still catches what it caught. A push
  of the workflow file on a testing branch runs the stand-in. By
  dispatch the input `server` chooses `daemon` (the default), `stand-in`
  or `both`, `checks` the checks (for example `c` alone). Two lines
  measure the reference server's count of writes applied and not
  acknowledged and read NA on the daemon
  (`NOT_ON_THE_DAEMON` in `tests/kernel/daemon_check.py`); the judge
  fails on any other NA. The log store's lines were removed in M1.T31. The job
  `which server` says in its summary what was chosen, and artifacts are
  named `daemon-rig-<image>-<server>`, and `daemon-rig-<image>-<server>-<variant>` when the dispatch input `clear_variant` is not `none`. **The jobs build the pull
  request merged with its base as the base was when the pull request
  was last pushed**: after another pull request has merged, the daemon
  they drove is not the one on `main`, and the rig is dispatched
  there after the merge. A green run is not a verdict on a
  failure with a request held: that one pin is WAITING, and the
  summary says so. Check g (M1.T23) puts the volume's
  directory on a device-mapper device that the rig switches to the
  `error` target, so a sync of the home image fails in the kernel: it
  pins that the next start serves what the disk holds and not what
  only the cache held, and what the daemon and the pool do when the
  disk fails at a start or while serving. Its negative control is a
  daemon from before the cache drop, by dispatch: `daemon_ref` with
  cd0e763's full id and `checks: g`, where five
  lines must differ (runs 43541748747 and 43555427037), the daemon's failure reason among them
  (`pin_failure_reason_is_the_images`, M1.T26: the reason the daemon
  gives for a failed image is read in four places). A start that
  the daemon refuses after a `kill -9` is a FAIL of the kill test's
  pins, not an error of the rig (M1.T31), and so is a daemon that
  ends with status 7, a request handed over twice by the driver
  (M1.3ac, M1.T34), or with status 8, a commit the driver refused
  (M1.3ac, M1.T35; check e drives one for a read, a write, a flush and
  a stop), or with status 9, a first fetch the driver refused or a start
  with no answer (M1.3ah, M1.T37; check e drives one at a start and at a
  take-over, and a serve that hangs there is a FAIL), or with exit 11, an orderly stop that waited `--stop-limit-s` (1 to 3600, default 10) for held requests and ended as after `kill -9` (M3.1b; status version 22 has `stop_left`; check e drives one with `--hold-read-in-store` and `--stop-limit-s 2` (M3.1b, #209), and a daemon image's judge counts 57 PASS names since #213, 32 on the stand-in, counted as PASS rows in the log, which includes the `c_declared` row; the summary table has 56 and 31); a refused start may change
  only the status file and the start token `volume.start`, which every
  open writes (M2.2b-1). Check f was removed with the log store. The summary
  says for each line whether it rests on the kernel, on the server, or
  only shows that the check works. Exit 2 is an error of the rig and
  not a verdict on the server. Read the summary's table and not the
  colour. When check c fails, download the run's `c-trace.tsv.gz` and
  run `skyzfs-blkcheck --replay c-trace.tsv VOLUME`: it replays that
  volume's calls through the model with no kernel and prints the same
  violation, or shows that the rig's bookkeeping and not the server was
  at fault. A replay that agrees with the rig does not show the server
  wrong: the trace holds the tool's calls, not the requests the server
  was handed, and a call can return long after the kernel completed it
  (in #58 a udev read held a page of a direct write's range across a
  kill, and the tool took the write for reissued). Since M1.T28
  check c runs with udev's watch on ublk devices off, and the artifact
  of a pass where a case failed keeps what the server was handed and
  answered (`c-cN.requests.tsv.gz`, `cd-` for the pass with the delay,
  from `serve --request-log` of a test-hooks build that has it) and the
  kernel's block trace on the same clock (`c-ftrace.txt.gz`): read the
  volume from both sides before calling such a failure a verdict. The
  line `obs_c_evidence` says what was kept; a pass with no block trace
  is an error of the rig. `skyzfs-c-repeat.yml` (dispatch) repeats
  check c's passes on one runner; its input `provoke` turns the watch
  back on and keeps buffered reads of each device going, which is how
  the late return was made on purpose, and `blkcheck_ref` builds the
  tool and its model from another commit under the same daemon.
- **The control rig.** `skyzfs-control-rig.yml` runs on a pull request
  that touches `crates/skyzfs-ublk-sys/`, `crates/skyzfs-ublk/`,
  `crates/skyzfs-blk/`, `crates/skyzfs-local/`, `Cargo.lock`,
  `Cargo.toml`, `rust-toolchain.toml`, `tests/lib/` or the rig's own
  files, and by dispatch; under three minutes per image. It runs the
  binding's kernel tests and then takes the binding through the
  driver's states with its test program, beside devices of the
  reference server. It fails when a line differs from the table
  `EXPECTED` in `tests/kernel/control_check.py`, in either direction. A
  kernel test that hangs or panics is a verdict on the binding (exit
  1), not an error of the rig.
- **The cut rig.** `skyzfs-cut-rig.yml` (M2.T1) runs on a pull request
  that touches `tests/kernel/cut*`, `tests/kernel/test_cut*`,
  `tests/kernel/logwrites.py`, `tests/kernel/replay_check.py`,
  `tests/lib/` or the workflow, on the four images, about thirty to
  forty minutes a job; a push of those files to a `skyzfs-testing*`
  branch runs Ubuntu 26.04 alone; by dispatch, `images` (a JSON list)
  and `recordings` (names separated by spaces; empty means all ten:
  life, slog, rewind, rewindsync, rewindf, multihost, config, stray,
  autotrim, full). It needs no daemon: each recording records a real
  pool with dm-log-writes under its device, `cut_ref.py` finds the cuts
  by design §5.2, and `cut_check.py` holds every cut against ZFS: zdb
  selects the uberblock the rings hold as the best, root block pointer
  included; every copy of every reachable block passes; the pool
  imports (with a rewind to its own group for a cut that does not open
  as itself); each session's cuts are the groups the `txgs` kstat
  committed with something written, in order. Exit 1 is a verdict (a
  cut that is not a whole pool, a control that differs from `EXPECTED`,
  a second cut of one state outside multihost), exit 2 the rig's own
  error, 64 a missing kernel feature. Read the summary's table for each
  recording and not the colour: `cuts`, `opens_as_itself` (rewind and
  rewindsync must be NOT_ALL, and the line says whether the abandoned
  state was whole), `sessions`, `import_syncs_before_return`, and the
  five wrong rules `ctl_*`, which are CAUGHT, or SAME where `EXPECTED`
  says so. Ubuntu 24.04 has ZFS 2.2.2's userland beside a 2.4.1 module,
  so its zdb is 2.2. A multihost pool that was not exported cannot be
  imported read-only on ZFS 2.4.1; the check imports it writable from a
  copy. The recorded pools in `tests/fixtures/pools` are what the
  daemon's parser and cut rule are tested against.
- **The cut rig on the daemon.** `skyzfs-cut-daemon.yml` (M2.T3) records
  the same ten pools through `skyzfsd` and holds the daemon's own cut
  lines, from its request log, against the reference: the count, the
  flush each cut falls on, its group and whether it opens as itself
  (`tests/kernel/cut_daemon_check.py`). Since stage 2a (M2.2 merged)
  the daemon runs with `--hold-cuts` and a holder beside the workload
  writes each cut being uploaded onto an image and releases it
  (`tests/kernel/cut_hold.py`); `held_content` holds every written cut,
  block by block, against the content rebuilt from the request log, and
  two more recordings run, `bound` (a cut abandoned at the bound) and
  `edges` (write-zeroes and discard), and since stage 2b `takeover`
  (four instances: added, taken over twice, added; the mark kept across
  a take-over and not across a created device) and since stage 2c `failed` (a
  volume that fails with cuts held ends with status 3, the next start is
  refused with 4 without `--acknowledge-failure`, the new state counts
  its cuts from 1 again), fourteen in all. A kill can tear the last line of
  the request log; the check takes it as lost only before a take-over's
  `start` on a 4096-byte boundary, with one writer thread. Ubuntu 26.04 and
  26.04-arm on a pull request. Exit codes and `recordings.tsv` as the
  cut rig's.
- **The sweep rig.** `skyzfs-sweep-rig.yml` (M4.T0, `docs/skyzfs-sweep-courses-plan.md`) serves with `--sweep` (the uploader's garbage collection, M4.4) on MinIO through the cut rig's upload stage (`tests/kernel/cut-record.sh` with `CUT_UPLOAD=1`, `tests/kernel/sweep-record.sh`), behind the counting proxy (`put_count.py`, whose log holds every request, DELETEs included); node B lists and checks the store (`objects`, `fsck`, `fsck --exact`, `rows`). The judge is `tests/kernel/sweep_check.py` with its table `EXPECTED` of controls. Courses: `srestart` (S0: a restart's first forced sweep with no write leaves the store exact at rest; the answer is recorded either way, line `s0_answer`) and `splain` (S1 and S2: t1 and t2 published, t1 retired, a forced sweep; t1's `snap/` and `skyzfs/manifest/` keys are DELETEd and gone, t2's kept, the status's deleted counts are the proxy's, nothing a live ref reaches is deleted, and no DELETEd key is PUT again). Both use `--sweep-first-s 86400` so that only the forced sweep runs. The segment phase is the course `skillput` (M4.T0, #368; the daemon killed with `--kill-at-upload put:5`, then a second instance with `--sweep`): every segment key PUT after the last commit is DELETEd and gone, nothing a live ref reaches is deleted, and no DELETEd key is PUT again; `splain` still pins `seg 0/0`. Ubuntu 26.04 and 26.04-arm on a pull request that touches the rig, the sweep, the uploader, the daemon or node B, and by dispatch (`images`, `courses`, `daemon_ref`). Exit 1 is a verdict (or a control that differs from `EXPECTED`), exit 2 the rig's own error, a premise not met included.
- **The MinIO image is pinned by digest** (M4.T0, #367, #370). Every
  job and rig that runs MinIO calls `tests/lib/minio-image.sh`, which
  reads the pin `tests/lib/minio-image.env`, pulls
  `ghcr.io/skyzfs/minio@DIGEST`, else the upstream registry by the same
  digest, checks the digest and tags the image `skyzfs-minio:pinned`. A
  job that runs MinIO uses only that tag
  (`tests/lib/minio_image_guard.py`, with its test
  `test_minio_image_guard.py`, fails on any other MinIO `docker run` or
  upstream name in a tracked file outside the pin file, `NOTICE` and
  `docs/`: do not spell the upstream name in this file). Exit 64 is a
  malformed pin file; exit 2 is MinIO not obtained, which is a registry
  outage, or a pin found in neither registry (the error of a pull
  request that moved it before the copy), or a registry serving another
  image: read the job's summary before a rerun. The dispatch-only
  `skyzfs-minio-mirror.yml` copies the pinned image to ghcr by digest
  (`skopeo copy --all --preserve-digests`, `tests/lib/minio-mirror.sh`)
  and checks the copy; the package is public only once an organisation
  owner has set it so, and until then the anonymous pull ends
  `VISIBILITY PENDING` and CI takes the upstream registry. `NOTICE`
  records what the image is (a community fork of MinIO under the AGPL,
  on Red Hat UBI 9). To move the pin, dispatch the mirror workflow with
  the new digest and tag first, then change the pin file in a pull
  request.
- **The node B rig.** `skyzfs-nodeb-rig.yml` (M2.T2) runs MinIO on the
  runner and, for the `life` and `slog` recordings, puts a reference
  cut into object storage through the engine (`bins/skyzfs-nodeb`, the
  uploader's stand-in) and reads it back as node B, which has only the
  bucket: it lists the refs, imports the pool read-only without its
  log device (`-m`), compares snapshot *t*'s files with the source's
  digests and checks every copy of every block. zdb cannot walk a cut
  whose intent log is on a log device it does not have, so the check
  gives zdb the log device as it was created; node B never has it
  (`nodeb_zdb_device`). Five controls must each be caught at their
  stage (`ctl_digest`, `ctl_early`, `ctl_lacks`, `ctl_later`,
  `ctl_hole`). Both 26.04 images on a pull request that touches its
  files.
- **The publish rig.** `skyzfs-publish-rig.yml` (M2.T7, `tests/kernel/publish_agent.py` is the stand-in agent) drives the daemon's channel (control protocol version 2, M2.6a) through six courses on Ubuntu 26.04: `pplain` (asks, refusals, a cut below G is never what `snap/t` names), `prewind` (a `-T` rewind with a publish waiting), `pkill`, `pkillman`, `pkillpub` (the daemon killed at each step of a publish), `pchannel` (refusals at the socket); node B imports what was published. Later courses: `ptrim`, `ptrimnw`, `ptrimkd` (M4.T0: a trim, then `zpool import -T` back to a group before it; the last two are its controls, `serve --plant rewind-not-whole`), `pretire` and `pkillret` (M2.7b); the full list is the dispatch input `courses` in the workflow. It runs on a pull request that touches `tests/kernel/`, the daemon's crates or the workflow. Three controls must be caught; the table `EXPECTED` pins each course's words. A request asked with a count from before a take-over or a rewind is refused `rewound` and asked anew.
- **The daemon uploads** (M2.4c; kept in the order the features came):
  - `skyzfsd create --endpoint E --bucket B --volume NAME` needs an
    encryption choice since M4.5f10: a passphrase source (or
    `--generate-passphrase-file PATH`), or `--no-encryption` (`--plain`
    on node B and the agent); with neither it exits 2 before any request,
    and so do node B's commands and the agent's `restore`, `browse` and
    `rebase`. Every rig script and workflow passes its choice
    explicitly; `tests/lib/encryption_choice_guard.py` (run by the
    tests) fails when a create site has none. It makes the
    volume in object storage (within 30 s, or finds it exactly so and
    takes it) and writes the file `remote` in the volume's directory;
    `serve` takes no store option, and a volume with no `remote` uploads
    nothing. Credentials only from the environment (`AWS_ACCESS_KEY_ID`,
    `AWS_SECRET_ACCESS_KEY`, `AWS_REGION`, else the ambient chain), never
    on a command line. A serve takes the volume's lease at its start (10 s
    limit): another holder's lease ends it with **exit 10** and writes
    only `volume.start` (no status file), unless `--serve-without-upload`
    serves without uploading; a store that does not answer is served and
    the uploader takes the lease later. `--holder` (default
    `<hostname>:<machine-id>`; a start with no machine id is refused) must
    name one daemon only: never serve a copy of a volume's files, a cloned
    VM image included, under the original's name. `--lease-ttl-s` is 3 to
    3600, 30 by default. The lease is let go at exit 0 and kept at any
    other exit.
  - `serve` begins a sync of the intent map's header on the helper at each
    release (M2.4d; **on by default since Q7**, #133).
    `--no-intent-header-sync` turns it off, only with `--hold-cuts`;
    `--intent-header-sync` no longer exists and a start given it exits 2.
    A benchmark entry that passes `--hold-cuts` alone therefore runs with
    the sync on after #133 and off before it: rows with the same label on
    either side are not the same configuration. The sync's cost is read in
    tps and latency, not in `intent_header_sync_ns` alone (writes into
    just-released regions wait).
  - Since F1 (#134) the refs row is version 2 (the 34 bytes of v1 plus the
    head's commit hash), judged and read by commit; the first commit after
    an upgrade is whole and writes v2; a downgrade to a daemon from before
    F1 stops uploads and is unsupported.
  - Status is version 32 now (`SKYZST32`, last bullets of this list; 8 to 31 are still read).
    What the older versions added: version 17 (M2.4e, 1032
    bytes; version 16 is still read, with no holes) added
    `intent_header_sync`, the header's syncs and times, and the hole set's
    keys (`cut_holes`, `cut_hole_chunks`, `upload_zero_blocks`). M2.4e
    records the image's holes when a state begins, so that until the
    state's first cut is committed and let go a write into a hole makes no
    copy and a whole cut reads such a run as one zero extent: a seed of a
    sparse volume lands under a load; a volume with no holes (`create
    --zero-fill`, a preallocated or written-through image) or a sparse one
    with real overwrites during the seed can still be abandoned at the
    bound again and again. Status version 15 (before M2.4d) added the
    `upload_*` and `lease_*` keys and `cuts_replaced`; cuts taken =
    uploaded + replaced + abandoned + held over a window of one serve.
  - The test-hooks build refuses `release` in a daemon that uploads, and
    has `serve --kill-at-upload put:N|swap:N` (SIGKILL after the Nth
    segment PUT, or after the Nth commit's swap and before its release,
    with one line on stderr), which the upload courses use instead of
    timing.
  - Since M3.8 step 4b the test-hooks build also has `serve --kill-at-evict
    mark:N|page:N|sync:N|punch:N` (SIGKILL inside the Nth eviction of a
    bounded `cache` volume, after its marks' clear, its page write or its
    map sync, or after the Nth chunk's punch, with one line on stderr),
    for a restart in the middle of an eviction.
  - Since M3.8 step 4c the test-hooks build also has `serve --plant
    hold-error|no-fallback|no-evict|no-wake|punch-first`, one rule of the
    holds or of eviction broken on purpose so that a rig shows its check
    catches it (a hold fails the write and the volume; no write goes past
    the bound; no pass; a held write runs again only on the once-a-second
    timer; the punch before the map's pages and sync, so `--kill-at-evict
    punch:N` loses a block); the last three only on a `cache` volume whose
    file records a bound (refused on any other: they would change
    nothing), and a default build refuses the option (exit 2). A sixth,
    `--plant no-start-check`, is the uploader's: its driver skips the
    start check (M3.8), so a `cache` volume restarted with no cut held
    keeps eviction not allowed and judges nothing until a cut's check, as
    before the check came (for testing's rigs that restart at the bound
    with no cut); refused on a volume that is not `cache` and with
    `--serve-without-upload` (exit 2). `--plant` may be given more than
    once (`--plant no-wake --plant no-start-check`): each plant does what
    it does alone and is refused as it would be alone; the same name twice
    is refused, and so are two pairs where the second changes nothing,
    `hold-error` with `no-wake` and `no-evict` with `punch-first` (all
    exit 2).
  - Since M3.7 (PR 1) `serve --hydrate[=MIB]` (1 to 4096 MiB a second, 32
    bare; any build) fetches a `cache` volume's absent blocks in the
    background, below the foreground and never past a hold or the free
    space a foreground write needs, with eviction off, and then promotes
    it to `complete` (the volume file rewritten by a new file, sync,
    rename and directory sync, and only then `present.map` removed); on a
    `complete` volume it does nothing; a bound that cannot hold every
    block is refused (exit 1). Status is version 27 (`SKYZST27`, 1760
    bytes: `cache_hydrate` and six more after version 26's keys; 24 to 26
    still read), and `skyzfs-agent restore --hydrate[=MIB]` passes the
    flag to its serve. The test-hooks build adds `serve --kill-at-promote
    new|rename|sync|remove` and three plants, `promote-map-first`,
    `hydrate-evicts` and `hydrate-overwrites`, on a usage line of their
    own (so the `|punch-first]` edit still holds), each with `--hydrate`
    only; a third refused pair is `no-evict` with `hydrate-evicts`. The M3
    notes' "M3.7: as built" has the rest.
  - Since M3.7 (PR 2) `skyzfsd demote --dir DIR [--bound BYTES]` makes a
    stopped `complete` volume a `cache` one with every block present, its
    base head: only where the last serve kept the intent map naming no
    region and head is the committed cut's commit (exit 2 otherwise; 1
    with no `remote`; 4 marked failed; 5 held or a device present); the
    volume is never served with the policy switched and the map not
    durable. The test-hooks build adds `demote --kill-at-demote
    token|map|synced|new|rename|sync` and the plants
    `demote-switch-first`, `demote-block-absent` and `demote-named-taken`
    (demote's own `--plant`, not serve's), and since M4.2
    `demote-unnamed`. Since M4.2 step 1 also names every region of the
    intent map: the next serve's first cut uploads every block and
    nothing is evicted until it is committed, and a demotion stopped
    while the volume is still `complete` is refused (2) until a cut is
    uploaded (`intent_named 0`); `--dry-run` prints a line that says so.
    The walk of `--hydrate` has
    eight fetches in flight since PR 2. The M3 notes' "M3.7 PR 2: as
    built" has the rest.
  - Since M3.10 (part 1) `skyzfsd rebase` takes `--keep-local` beside
    `--discard-local` (exactly one): the volume's content kept, every
    absent block fetched from the old base, the base then the approved
    head; `--keep-local --abort --yes` rolls a keep back before it gives
    the held cuts up (2 after). Exit 17 the old base cannot be read, 18
    too little free space (before the keep began nothing is changed; while
    it fetched, the record is kept). Each batch made firm says `keep:
    batch N firm` on stderr. The record is version 2 (248 bytes) for a
    keep only. The test-hooks build adds `--kill-at-rebase`
    `fetch:N|firm|batch:N|copies|rebased` (with `--keep-local`) and
    `abort` (with `--abort`), refusing (2) a point the rebase asked never
    reaches, and `rebase --plant keep-base-early|keep-evict-early|
    keep-copies-first|keep-no-slot-check|keep-no-refusal` (keep only). The
    M3 notes' "M3.10 part 1: as built" has the rest.
  - Since M3.10 (part 2) `skyzfs-agent rebase` takes `--keep-local` too,
    and `--keep-local --abort --yes`: the same lock (8), record (6),
    publish-under-way (1; not for an abort) and pool checks (14) as the
    discard, then `skyzfsd rebase --keep-local --pool-exported=agent` (an
    abort: `--keep-local --abort --yes`), its 17 and 18 passed through as
    the agent's 17 (`OLD_BASE`) and 18 (`NO_SPACE`); a keep is let run 24
    h, a discard or an abort 15 min. The agent adds no test hook: rigs
    drive the daemon's `--kill-at-rebase` and `--plant` on `skyzfsd`
    itself.
  - Since M3.9's preparation status is version 28 (`SKYZST28`, 1816 bytes;
    24 to 27 still read): the counts of fills passed through at ENOSPC and
    of the reads answered from them (`cache_enospc_passed`,
    `cache_enospc_reads`, `cache_enospc_channel_reads`, none of them in
    `cache_passed`), `cache_held_longest_ms`, `cache_fetching_bytes` and
    its `_max`, and `held_max` after `held`; the agent's reads (the
    channel's `read`) that wait for a fill at ENOSPC are answered from the
    fetched content; a start in another boot deallocates dropped blocks in
    whole write units only; and `demote --dry-run` checks everything and
    changes nothing (exit 0, 2 refused, 1 cannot tell). The M3 notes'
    "M3.9 prep: as built" has the rest, the G2 reading table and the
    page-size audit.
  - Since M4.1 part A status is version 29 (`SKYZST29`, 2016 bytes; 8
    to 28 still read, the agent's `hold.rs` 24 to 29): the bytes PUT, 25
    fields at 1816 to 2008, printed right after `held_max`
    (`put_bytes_*` and `committed_bytes_*` by kind, `lost_resent_bytes`,
    `lost_cut_bytes`, `abandoned_bytes` (0 by construction: a tripwire),
    `not_a_cut_lease_bytes`, `not_a_cut_publish_bytes`,
    a reserved slot at 1936 (written 0, read by nothing), the SDK's resends
    `put_bytes_sdk_extra_cut` and `_not_a_cut`, `put_sdk_interceptor` (1:
    counted and told by view), and the sampled `last_cut` and
    `last_cut_bytes_*`). Windows are differences of two looks.
  - **Discard tracking** (M4.2, `docs/skyzfs-m4-discard-plan.md`): on a
    `complete` volume that holds cuts, a discard sets a bit `D` per block
    in the open map (on the queue's thread, in arrival order; a write or
    write-zeroes clears it), a cut reads its `D` blocks as zeros and
    uploads them as holes with no read; copies stay decided by `C` alone.
    `D` is in memory only: a restart forgets it (a cut then carries
    content). A `cache` volume notes no discard. A cut that follows a
    rewind (the first of its fall, or a group not above the cut before)
    abandons every held cut, marks the open epoch whole and clears every
    `D` before its own freeze, so that cut is whole; a start does it once
    where the restored newest cut follows a rewind by the rings, also
    after a kill or take-over between an applied uberblock and its flush
    and after a clean stop with export where a group was synced with no
    flush the daemon saw (`zfs_nocacheflush=1`): the held cut under
    upload is abandoned and the next cut is whole, a cost the lead
    accepted (it cannot be told from `-F`). Status is version 30
    (`SKYZST30`, 2048 bytes; the agent's `hold.rs` reads 24 to 30):
    `upload_discard_saved_blocks` in the slot at 1936 (no longer
    reserved), and `upload_discard_holes`, `discard_ops`,
    `discard_blocks`, `discard_start_whole` at 2016 to 2040 (0 in a file
    of an older version). The holder's map listing (`cut_map`) names a
    held cut's `D`-only blocks too. The test-hooks build adds `serve
    --plant discard-keeps-on-write|give-no-mask|d-not-cleared-at-let-go|
    d-by-c-summary|rewind-keeps-d|rewind-not-whole|no-rewind-start-check`
    and `serve --kill-at-freeze mark` (SIGKILL where a rewind's trigger
    fires, before its whole mark and its cut's freeze are stored), each
    refusing the serve (exit 1) on a `cache` volume and on one that
    holds no cuts; a default build refuses them (exit 2).
    `skyzfs-agent run` prints one line at its first round when the
    pool's `autotrim` is off (no refusal). The M4 notes' "M4.2: as
    built" has the rest.
  - Status version 31 (`SKYZST31`, 2328 bytes; M4.4, `docs/skyzfs-m4-gc-design.md`) adds the 35 `sweep*` keys at 2048 to 2320 (`sweep_last_why`: none, forced, asked, first, growth, retire; `sweep_last_ended`: none, done, refused, given-up, failed), opt-in by `serve --sweep` (the age margin is 15 s; `fsck --exact` has none). Status version 32 (`SKYZST32`, 2488 bytes; M4.5f3) adds 20 keys at 2328 to 2488 for encrypted volumes (`encryption`, `key_id`, `put_bytes_crypto`, `auth_failures_*`, `refs_seq_*`, `refs_replay_refusals_*`, `refs_refused`, `sb_generation`, `sb_refused`, `kdf_unlocked`, `segment_id_reused`, `refs_walk_missing`, `accept_refs_refused`), all 0 on a plain volume; the agent's `hold.rs` reads 24 to 32. The M4 notes' "M4.5f3: as built" has the rest. Passphrase sources, the KDF lock directory (`/run/skyzfs`, `--kdf-lock-dir`) and the exit 19 for a passphrase that does not open (M4.5f1, f2) are in the M4 notes' sections for those steps and the plan `docs/skyzfs-m4-encryption-daemon-plan.md`.
  - **The meter** (M4.1, `docs/skyzfs-m4-metrics-plan.md`):
    `skynbd_store::MeteredStore` is a view (cut, lease or publish) of one
    `Meter` per serve, beneath each `ObjectRefStore`, over an `S3Store`
    client of its own whose interceptor counts the SDK's resends as the
    view's. A new caller that PUTs to the bucket in `serve` takes one of
    the three views (`upload::connect_views`), never a bare store, or its
    bytes escape the partition. The driver charges each attempt's ledger
    by the step that ends it (`Driver::with_meter`). The M4 notes' "M4.1
    part A: as built" has the rest.
  - **The metrics endpoint** (M4.1 part B): `skyzfsd serve` and
    `skyzfs-agent run` take `--metrics-listen IP:PORT` (a loopback IP
    literal only, else exit 2) or `--metrics-socket[=PATH]` (mode 0600;
    bare, `metrics` in the volume's run directory or the agent's `DIR`),
    off by default; one that cannot listen refuses the start (exit 1).
    `GET /metrics` only, Prometheus text 0.0.4, one scrape at a time
    within 2 s each way (`skyzfs_control::metrics`). The daemon shows its
    last status, every key by `status::KINDS` (a new status key needs its
    kind there, or a test fails). Counters reset at each start; bytes PUT
    between the last scrape and a `kill -9` are recorded nowhere. The M4
    notes' "M4.1 part B: as built" has the names.
- **A pool whose device was deleted goes on reading ONLINE while it
  only writes**, and posts tens of thousands of events a second. A tool
  that reads `zpool events` from it does not come to an end: cut such a
  read with `head` and a limit. A writer or reader on a pool whose
  device has no server does not end when told to: never wait for one
  without a limit (`job_end` in `tests/kernel/daemon-rig.sh`).
- **Failed-volume observations.** `skyzfs-failed-volume.yml` runs by
  dispatch only. It records what a pool does when its device is deleted
  under it and judges nothing.
- **A command on a suspended pool may never return and cannot be
  killed**, and `timeout(1)` waits for such a child. Scripts that touch a
  pool after a failure use `lim` from `tests/lib/lim.sh`, with the
  command's output in files and not in a command substitution.
- **The benchmark runs by dispatch only** on `main` and
  `skyzfs-*` branches: dispatch `topology-bench.yml` with the branch as
  the ref. A push no longer starts it there. On any other branch but
  `main`, a push that touches `topology-bench.sh`, `tests/lib/gnu-dd.sh`
  or the workflow still starts thirteen runner jobs.
- **The daemon in the benchmark.** The topology `zfs-skyzfsd` serves
  the pool's data device with a release build of `skyzfsd`. Its summary
  judges a daemon row against the model (`zfs-slog`) by the mean of
  the two model rows that enclose it in the sequence (M1.T12): put a
  model row at least every third row, first and last. A row gets a
  verdict only when both model rows ran on the same machine with its
  clients, duration and `TB_MEM_LIMIT`, had no origin delay
  (`origin_delay_ms: 0`; the workflow's default is 10), and differ by
  at most 10% of their mean. Anything else ends with NO VERDICT and
  says why, which is not a failure of the run. The criterion itself is
  a median over rows and jobs (design §9), not one row's verdict.
  Since M1.T11 an entry may name `TB_SKYZFSD_REF=<commit or branch>`
  and runs that build of the daemon, so several builds are compared in
  one job; `TB_SKZ_TIME_REF=<ref>` reads the job's times with that
  ref's `skz_time.py` (name the newest daemon's). Each job starts with
  a disk-sync line that says whether the machine's syncs are slow or
  fast, and the work disk's mount options and write cache.
  `TB_SYSCALLS=1` on an entry traces the daemon's system calls and
  `TB_PERF_RECORD=1` records a profile of it (M1.T15); a row that was
  traced or recorded counts for no ratio. Since M2.T4 an entry's
  `TB_SKYZFSD_REF=<ref>+hooks` builds that daemon with its test hooks,
  and `TB_SKZ_RELEASE=N` runs a releaser beside it
  (`tests/bench/cut_release.py`) that releases the cut being uploaded
  once N-1 newer cuts have been taken, as an upload would (with N > 1
  the cuts in between are replaced, never uploaded); without it a daemon with
  `--hold-cuts` never releases a cut and the row is the copy path's
  worst case. A release row gives its releases in the window.
  `TB_SKYZFSD_MEM` starts the daemon in a memory cgroup of its own, and
  postgres runs in a cgroup of its own in every row; rows from before
  M1.T12 are not known to be comparable in tps with rows after it. The
  script records and exits 0 whatever the ratio.
- **Runner noise.** Two GitHub runner VMs differ by more than most
  effects being measured. Compare configurations only on one runner (the
  workflow's `sequence` input), and say how many runs a number rests on.
- **Do not weaken a test to make it pass.** Report it.
- **Commit messages** say what changed and why, in plain words. No model
  names and no session identifiers.

## Reporting a work package

The pull request's description is the report. It has:

1. the work package and the commit range,
2. what was done against each acceptance criterion,
3. how it was verified: the commands and their results, and links to any
   CI runs,
4. what is not done, and what you are unsure of.

Send the lead a message with the link and anything that needs a
decision. A reviewer who is not on this project reads the description
cold, so write it for them.
