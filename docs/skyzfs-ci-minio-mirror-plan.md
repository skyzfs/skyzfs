# A mirror for the MinIO image in CI: plan (M4.T0)

On 2026-12-16 jobs failed at the implicit pull of `docker run ...
pgsty/minio:RELEASE.2026-08-04T00-00-00Z` with `failed to authorize:
failed to fetch oauth token` / `authentication required - incorrect
username or password` (exit 125): Docker Hub's token service, not the
changes under test, yet each job ended red or as its rig's own error.
Counted as the jobs that failed in attempt 1 of each run created on
2026-12-16 UTC (`gh api repos/skyzfs/skyzfs/actions/runs/ID/attempts/1/jobs`;
a rerun replaces the run's own job list, so that list undercounts),
by failed step: #313 at fa63ca19, 17 at `Start MinIO` and 2 at the
k3s action's buildkit pull, 19 in all; #313 at 14c8253d, 1 and 2;
#320 at e8ec7c81, 130e1f43 and 143ed136, 9, 2 and 15 at `Start MinIO`;
`main` at d449a47f, 2 at `Start MinIO`, 2 at buildkit, 1 at binfmt.
This plan makes a job take the image from a copy of our own, by
digest, and go to Docker Hub only when the copy fails, in the manner of
`tests/lib/apt-fallback.sh`.

## Where the image is pulled today

Every site pulls by tag, implicitly, inside `docker run` (line of the
`docker run`, then of the image):

| site | lines | used by |
|---|---|---|
| `.github/workflows/ci.yml` | 303, 305 | pull requests |
| `.github/workflows/e2e.yml` | 63, 65 | pull requests |
| `.github/workflows/nightly.yml` | 139, 141 | schedule, dispatch |
| `.github/actions/bench-setup/action.yml` | 35, 37 | `bench-nightly.yml` (schedule, dispatch) |
| `tests/bench/minio.sh` | 48 (`IMAGE=`), 54 | `skyzfs-store-delay.yml` (pull requests on `minio.sh`); by dispatch only: `topology-bench.yml`, `skyzfs-m39-pilot.yml` (through `.github/actions/m39-node`), `skyzfs-m39-restore.yml`, and `skyzfs-eff-rig.yml` (through `tests/kernel/eff-record.sh:348`; its pull-request paths do not include `minio.sh`) |
| `.github/workflows/skyzfs-` `agent-rig.yml`, `cache-rig.yml`, `nodeb-rig.yml`, `powercut-rig.yml`, `cut-daemon.yml`, `publish-rig.yml`, `restore-rig.yml` | 237, 239; 462, 464; 101, 103; 124, 126; 182, 184; 154, 156; 239, 241 | pull requests |

`docker start/stop minio` (the rigs' `*_S3_UP`, `minio.sh`) pull
nothing; `docs/manual-testing.md:33` is a manual recipe and stays.

## 1. Where the image comes from

The tag names an OCI index (Docker Hub's API on 2026-12-16):
`sha256:b6bfe7239bfc83fb90d31612d9704d86039dd714f7904b3f1ad68f211e602372`,
with linux/amd64 and linux/arm64 manifests and two attestation
manifests. Both architectures are needed (the arm64 rigs).

**The rule (decided): the copy first, Docker Hub only as the fallback.**
The outages are Docker Hub's, and a pull by digest cannot drift. A
Docker Hub digest alone stops a moved tag, but a token outage fails a
pull by digest as it fails one by tag.

The copy, `ghcr.io/skyzfs/minio`, keeps the index's bytes, so one
pinned digest names the image in both registries (section 2 says how it
is made). Runners reach ghcr.io (`images.yml` pushes there); once the
package is public (the gate in section 4) every job, a fork's included,
pulls it with no login. `images.yml`'s cleanup names only its own two
packages.

Not chosen: `mirror.gcr.io` (holds only what was pulled through it
lately), a `docker save` tarball in the Actions cache (evicted after 7
days unused), the bare MinIO binary (the rigs `docker stop/start/cp`,
and `minio.sh` puts netem in the container). The cost: ghcr.io and
Docker Hub down together fail both. The gain: the copy outlives the
fork withdrawing its tag, as `minio/minio` left Docker Hub in 2026-09.

## 2. How the digest is verified

`tests/lib/minio-image.env` (sourced by bash) holds the copy's name,
Docker Hub's name, the tag (for people; never pulled) and the index
digest. Every pull is `NAME@sha256:...`; Docker refuses bytes that do
not match the digest asked for, and the index names every manifest,
config and layer below it by digest, so the same pin is the same image
from either registry. The script then tags it `skyzfs-minio:pinned`,
the name every `docker run` uses. Whether the image is already present
is judged by its `RepoDigests`, never by the local tag; `minio.sh up`,
called once per benchmark row, pulls only the first time.

A moved upstream tag changes nothing in CI; the mirror workflow reports
what the tag names now (a notice). Moving the pin: dispatch the mirror
workflow with the new digest, then a pull request changes the file.

**The mirror workflow** (`skyzfs-minio-mirror.yml`, dispatch only, the
only one with `packages: write`, by `GITHUB_TOKEN`; the testing session
dispatches it after it merges and before any pull request that moves
the pin) uses skopeo alone, for the copy and for every check: one tool,
so nothing is copied by one tool and checked by another. It runs
`skopeo --version` first and, if skopeo is missing, installs it with
apt (after `apt-fallback.sh`) or stops before copying anything; the
cost is that apt install, a few seconds, on an image without it. No
`crane`, and never `docker buildx imagetools create` (it rebuilds the
index). (a) It copies from `docker://docker.io/pgsty/minio@sha256:PIN`,
never from the tag, with `skopeo copy --all --preserve-digests` (every
instance, attestations included; it fails rather than re-encode);
(b) pushes with the release name as tag, so no cleanup of
untagged versions can remove it; (c) checks `sha256sum` of `skopeo
inspect --raw` of the copy's index against the pin, and (d) of each
child manifest the index names against its digest; (e) pulls the copy
by digest with no login on amd64 and arm64.

## 3. What a job does: the copy, then Docker Hub

A new script, `tests/lib/minio-image.sh`, in the conventions of
`apt-fallback.sh`. It runs as a workflow step of its own, before the
step that starts MinIO, at every site: the 11 that run `docker run`
and each workflow that calls `minio.sh up`. That way its words reach
the job's log and summary whatever the later step does with its
output; `minio.sh up` also calls it, and then finds the image present
and says so in one line of its log, nothing in the summary. Of the callers of `minio.sh up`, only the efficiency
rig loses the script's output if it is left to `minio.sh`:
`skyzfs-eff-rig.yml:248-251` runs the recorder under `sudo env`, which
does not pass `GITHUB_STEP_SUMMARY`, and `tests/kernel/eff-record.sh:348`
sends `minio.sh up`'s output to `minio.log`, which no step reads. It
needs the step of its own before the recorder. The others call it from
a workflow step, with the summary set and the output in the job's log:
`skyzfs-store-delay.yml:79`, `skyzfs-m39-restore.yml:130`,
`.github/actions/m39-node/action.yml:96` (for `skyzfs-m39-pilot.yml`),
`topology-bench.yml:328` and `:473` (MinIO started anew after each
upload row: the image is present by then). They get the step too, so
that every site says the same thing in the same place.
`tests/kernel/m39-pilot.sh`, `m39-restore.sh` and
`tests/bench/topology-bench.sh` call `minio.sh` only for `delay`,
`usage` and `pause`/`unpause`, which pull nothing.


- **When it acts.** If the pinned image is already present it pulls
  nothing and says one line, `minio-image: sha256:... present, nothing
  pulled`, in the log and not in the summary, as `apt-fallback.sh` says
  "nothing changed" on its own no-op path. The line is chosen over
  checking a recorded call trace: it costs one line, and it is evidence
  wherever the output goes (the eff rig's `minio.log` included) with no
  tracing to set up. Otherwise it pulls the copy by digest; only when that fails
  (any exit, cut at 120 s) does it pull from Docker Hub by the same
  digest. When the copy answers it says one line in the log and nothing
  in the summary.
- **What it says.** On a fallback, in the log and the job's summary:
  "**MinIO image: Docker Hub is in use.** ghcr.io/skyzfs/minio@sha256:...
  could not be pulled (*the first error line*), so this job runs the
  same image, by the same digest, from docker.io/pgsty/minio." and a
  `::notice title=MinIO image::`. A fallback means our copy failed (gone,
  private, or GitHub's registry down), which wants a look.
- **What it never changes.** No `docker login`, no daemon configuration
  or restart, no pull by tag, no push. It adds one local tag, on a
  self-hosted runner too.
- **When neither source gives the image**, it tries each once more
  after 30 s, then sorts the errors. `manifest unknown` or `not found`
  from both: "the pin is in neither registry", which in a pull request
  that moves the pin is that pull request's own error. Anything else
  (auth, 429, 5xx, a name that does not resolve, a timeout): "a registry
  outage, not the change under test", with each registry's first error
  line. Exit 2 either way; a rig turns it into its own error as it does
  today for "MinIO did not answer"; `ci.yml`, `e2e.yml` and
  `nightly.yml` fail the step with those words. Exit 64: a pin that is
  not `sha256:` and 64 hex digits. An image that is pulled and then
  fails to serve is not hidden: the `docker run` and the health wait
  stay as today.

## 4. What changes, and in which order

| file | change | size |
|---|---|---|
| `.github/workflows/skyzfs-minio-mirror.yml` | new, dispatch only: copy, verify, tag drift, canary | about 110 lines |
| `tests/lib/minio-image.env`, `minio-image.sh`, `test_minio_image.sh` | new: the pin, the pull, the unit test | 5, about 120 (half header), about 150 lines |
| `ci.yml`, `skyzfs-ci.yml` | run the unit test beside `test_apt_fallback.sh` | 1 line each |
| the 11 sites above other than `minio.sh` | a step that runs the script; the image becomes `skyzfs-minio:pinned` | about +4 -1 each |
| `skyzfs-store-delay.yml`, `skyzfs-m39-restore.yml`, `m39-node`, `topology-bench.yml`, `skyzfs-eff-rig.yml` | a step that runs the script before the one that starts MinIO | about +3 each |
| `tests/bench/minio.sh` | call the script in `up`; `IMAGE=` | about +3 -1 |
| `CLAUDE.md`, "Package mirrors" | a paragraph on the image's fallback | about 8 lines |

Two pull requests and a gate between them:

1. **The mirror workflow alone**, the digest a required input; it starts
   no rig. After it merges the testing session dispatches it.
2. **Gate, an owner's job (OWNER item 37).** An owner of the organization
   makes the package `ghcr.io/skyzfs/minio` public (its settings, then
   visibility; perhaps also the organization's setting that lets
   container packages be public; `ghcr.io/skyzfs/skynbdd` is pulled
   anonymously already). Without it every pull of the copy fails and
   each job falls back. In the same item: **may we redistribute the
   AGPL-3.0 MinIO image (the pgsty fork) publicly under the
   organization's name**, and is a label or package description that
   points to the fork's source at that release enough? The second pull
   request waits for both answers and for the mirror workflow's
   anonymous pulls (e).
3. **The second pull request, the rest.** It touches `tests/lib/` and
   the rigs' workflows, so it starts every rig whose paths name them
   (hours of runners), which shows the pull-request sites (and
   `skyzfs-store-delay.yml`) get the image through the script. After it
   merges, one dispatch each shows the others: `nightly.yml`,
   `bench-nightly.yml`, `topology-bench.yml` (one short entry with a
   MinIO row), `skyzfs-m39-pilot.yml`, `skyzfs-m39-restore.yml` and
   `skyzfs-eff-rig.yml` (a short recording, `k: 2`, on one image and
   one autotrim setting: `probe: true` stops at `eff-record.sh:245`,
   before MinIO starts). In each, the script's own step must stand
   before the step that starts MinIO, with its line in the job's log,
   and the eff rig's `minio.log` must hold the script's line "present,
   nothing pulled" and no pull. The fallback's words in the summary are
   the canary's, which runs the same script as a step of its own. Then
   the canary.

## 5. Tests

**Unit test** (`tests/lib/test_minio_image.sh`, no network): a stand-in
`docker` first on `PATH` logs every call and answers `pull`, `image
inspect` and `tag` from a scenario. Cases: the copy answers (one pull,
empty summary); the copy fails with the 2026-12-16 text (Docker Hub
pulled, summary and notice name Docker Hub); both fail with auth errors
(exit 2, "registry outage"); both answer `manifest unknown` (exit 2,
"the pin is in neither registry"); one of each (outage words); image
already present (no pull, the "present, nothing pulled" line in the
log, nothing in the summary); a pull that succeeds but whose `RepoDigests`
lack the pin (not tagged, next source tried: a guard that a healthy
daemon never trips); a malformed pin (64). Every case asserts from the call log that the copy
was asked first and that there was no `login`, no pull by tag, no `push`.

**Canary**, a job of the mirror workflow (dispatch only, input `images`
as in `skyzfs-mirror-canary.yml`). Input `fault` plants one fault per
pin through the script's settings, as `APT_FALLBACK_LOOKUP` does; MinIO
must answer `/minio/health/live` wherever an image was got:

| fault | planted by | pin |
|---|---|---|
| none | | the copy used, summary silent |
| copy | the copy's name set to one that does not exist | Docker Hub used, the summary names Docker Hub |
| hub | Docker Hub's name set to `docker.io/pgsty/minio-absent` | the copy used, summary silent (Docker Hub never asked) |
| both | both of the above | exit 2, "registry outage" (an anonymous pull of a missing repository is answered as denied, on both registries) |
| digest | the pin set to `sha256:` and 64 zeros | "the pin is in neither registry", no pull by tag, nothing tagged, exit 2 |
| stale | `skyzfs-minio:pinned` first tagged to a `FROM scratch` image built on the runner | the local tag not trusted: pulled and tagged anew |
| tag | the drift check asked about `latest` | a notice, the job green |

The plants are missing names, not auth failures; only the unit test
reproduces the 2026-12-16 text.

## 6. Not decided, and what I am unsure of

- Whether skopeo is on the image the mirror workflow runs on (the
  workflow checks, and installs it or stops); `--preserve-digests` is
  meant to keep the index byte for byte, and checks (c) and (d) show
  whether it did.
- The digest above is from Docker Hub's API, not a pull here; the first
  mirror run confirms it.
- That ghcr.io and Docker Hub answer `manifest unknown` for a missing
  digest in an existing repository, and "denied" for a missing or
  private repository, as the sorting in section 3 assumes; the canary's
  `digest` and `both` rows pin it.

## 7. The other Docker Hub pulls: out of scope, a work item of their own

The same outage failed some of these (the k3s smokes, run 49894005427,
at `docker pull moby/buildkit`; `images.yml`, run 49894005524, at
`tonistiigi/binfmt`). They are out of this plan's scope; a work item of
their own would give each a copy by digest on ghcr.io, as follows.

| image | pulled at | failed | what would be needed |
|---|---|---|---|
| `moby/buildkit:buildx-stable-1` | `docker/setup-buildx-action` at `.github/actions/k3s-cluster/action.yml:19` (both k3s smokes) and `images.yml:56` | yes | a copy, given as `driver-opts: image=ghcr.io/skyzfs/buildkit@sha256:...`; the action has no fallback of its own, so copy only, or a step before it that pulls copy-then-Hub and names the result |
| `tonistiigi/binfmt:latest` | `docker/setup-qemu-action` at `images.yml:53` (push to main and tags only) | yes | a copy, given as the action's `image:` input |
| `rust:1-bookworm`, `debian:bookworm-slim` | `Dockerfile:18, 121, 133`, built by `images.yml` and the k3s action | not reached | copies behind build arguments; `rust:1` moves, so pinning it changes the build, a decision of its own |
| k3s's own images (pause, coredns, local-path) | containerd in k3s, `.github/actions/k3s-cluster/action.yml:54` | not reached | k3s's airgap tarball from its GitHub release beside the pinned binary, checked by its sha256 |
| `busybox:1.36` | the pods in `tests/k3s/*.yaml` (8 files) | not reached | a copy imported with `k3s ctr images import`, or the pods naming the copy |

The CSI sidecars come from `registry.k8s.io` and the project's own
images from ghcr.io or local tags, so they are not Docker Hub pulls.
