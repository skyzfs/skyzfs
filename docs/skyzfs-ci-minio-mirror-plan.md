# A mirror for the MinIO image in CI: plan (M4.T0)

Status: plan only. Nothing here is built.

On 2026-12-16 about 15 jobs of #320 and 10 of #313 failed at the
implicit pull of `docker run ... pgsty/minio:RELEASE.2026-08-04T00-00-00Z`
with `failed to authorize: failed to fetch oauth token` / `authentication
required - incorrect username or password` (exit 125). That was Docker
Hub's token service, not the change under test, yet each job ended red
or as its rig's own error. This plan makes such a job take the same
image from a second registry, as `tests/lib/apt-fallback.sh` does for
apt mirrors.

## Where the image is pulled today

Every site pulls by tag, implicitly, inside `docker run` (line of the
`docker run`, then of the image):

| site | lines | used by |
|---|---|---|
| `.github/workflows/ci.yml` | 303, 305 | pull requests |
| `.github/workflows/e2e.yml` | 63, 65 | pull requests |
| `.github/workflows/nightly.yml` | 139, 141 | schedule |
| `.github/actions/bench-setup/action.yml` | 35, 37 | `bench-nightly.yml` |
| `tests/bench/minio.sh` | 48 (`IMAGE=`), 54 | `topology-bench.yml`, `skyzfs-store-delay.yml`, `skyzfs-m39-pilot.yml`, `skyzfs-m39-restore.yml`, `.github/actions/m39-node` |
| `.github/workflows/skyzfs-agent-rig.yml` | 237, 239 | pull requests |
| `.github/workflows/skyzfs-cache-rig.yml` | 462, 464 | pull requests |
| `.github/workflows/skyzfs-nodeb-rig.yml` | 101, 103 | pull requests |
| `.github/workflows/skyzfs-powercut-rig.yml` | 124, 126 | pull requests |
| `.github/workflows/skyzfs-cut-daemon.yml` | 182, 184 | pull requests |
| `.github/workflows/skyzfs-publish-rig.yml` | 154, 156 | pull requests |
| `.github/workflows/skyzfs-restore-rig.yml` | 239, 241 | pull requests |

`docker start minio` / `docker stop minio` in the rigs' `CUT_S3_UP`,
`PC_S3_UP` and `minio.sh` pull nothing. `docs/manual-testing.md:33` is
a manual recipe and stays as it is.

## 1. Where the image comes from

The tag names an OCI index (Docker Hub's API on 2026-12-16):
`sha256:b6bfe7239bfc83fb90d31612d9704d86039dd714f7904b3f1ad68f211e602372`,
with linux/amd64 and linux/arm64 manifests and two attestation
manifests. Both architectures are needed (the arm64 rigs).

**Recommended: a copy on ghcr.io, by digest.** `ghcr.io/skyzfs/minio`,
copied from Docker Hub with the index's bytes unchanged (`skopeo copy
--all --preserve-digests`, or `crane copy`), so that the one pinned
digest names the image in both registries. The runners already reach
ghcr.io (`images.yml` pushes there). The copy is made by a new workflow,
`skyzfs-minio-mirror.yml`, dispatch only, the only one with `packages:
write`, logged in with `GITHUB_TOKEN`. The testing session dispatches it
once after it merges and again each time the pin moves, before the pull
request that moves the pin. The repository is public; once the package
is public too (a one-time setting of the package, by an owner of the
organization), every job, a fork's included, pulls it with no login.
`images.yml`'s cleanup names only its own two packages, so it never
touches this one.

**Not enough alone: the Docker Hub digest.** Pulling
`docker.io/pgsty/minio@sha256:...` stops a moved tag from changing CI,
but an outage of Docker Hub's token service fails a pull by digest as it
fails one by tag. It is half of the plan (section 2), not the remedy.

Trade-offs, and what was not chosen:

- ghcr.io is still GitHub's own service; an outage of GitHub's
  registry together with Docker Hub fails both. A copy also protects
  against the fork withdrawing the tag, as `minio/minio` left Docker Hub
  in September 2026.
- `mirror.gcr.io` (Google's cache of Docker Hub) needs no work from us,
  but only holds what someone pulled through it recently; not a pin.
- A `docker save` tarball in the Actions cache: no package to publish,
  but the cache evicts after 7 days unused and the Rust caches compete
  for its 10 GB.
- The MinIO binary from the fork's releases, no container: the rigs use
  `docker stop/start/cp/inspect` and `minio.sh` reaches the container's
  network namespace for netem. Too large a change for an outage.

## 2. How the digest is verified

One file holds the pin, `tests/lib/minio-image.env` (sourced by bash):
the upstream name `docker.io/pgsty/minio`, the tag (for people; never
pulled), the index digest, and the mirror `ghcr.io/skyzfs/minio`. Every
pull is by digest (`NAME@sha256:...`). Docker checks the bytes it
receives against the digest it asked for and refuses others, from
either registry. After the pull the script checks that `docker image
inspect --format '{{json .RepoDigests}}'` holds an entry that ends in
`@` and the pin (Docker writes Docker Hub's names short, `pgsty/minio@`), then
tags it with a local name, `skyzfs-minio:pinned`, which is what the
`docker run`s name. An image whose digest is not the pin is never
tagged and never run.

When the upstream tag moves, nothing in CI changes. The mirror workflow
reports what the tag names now beside the pin (a notice, not a failure).
Moving the pin is a pull request of its own: dispatch the mirror
workflow with the new digest first, then change the file.

## 3. What a job does when Docker Hub fails

A new script, `tests/lib/minio-image.sh`, run by each site before its
`docker run`, in the conventions of `apt-fallback.sh`:

- **When it acts.** If an image whose `RepoDigests` hold the pin is
  already present (judged by digest, never by the local tag) it pulls
  nothing. Otherwise it pulls from Docker Hub by digest; only when that
  fails (any exit, cut at 120 s) does it pull from the mirror. When the
  Docker Hub pull succeeds it says one line in the log and nothing in
  the summary.
- **What it says.** On a fallback, in the log and the job's summary:
  "**MinIO image: the mirror is in use.** docker.io/pgsty/minio@sha256:...
  could not be pulled (*the first error line*), so this job runs the
  same image, by the same digest, from ghcr.io/skyzfs/minio." and a
  `::notice title=MinIO image::`.
- **What it never changes.** No `docker login`, no registry mirror in
  the daemon's configuration, no restart of Docker, no pull by tag, no
  push. It adds one local tag; on a self-hosted runner that is all it
  leaves behind.
- **When neither source answers**, it tries each once more after 30 s,
  then says in the summary which error each registry gave and that this
  is a registry outage, not the change under test, and exits 2. Each
  site turns that into its rig's own error as it does today for "MinIO
  did not answer" (`summary.md` with "the rig's own error, not a
  verdict", exit 2); the jobs in `ci.yml`, `e2e.yml` and `nightly.yml`
  fail the step with that message. Exit 64 is a usage error (a pin that
  is not `sha256:` and 64 hex digits).

## 4. What changes, and in which order

| file | change | size |
|---|---|---|
| `.github/workflows/skyzfs-minio-mirror.yml` | new, dispatch only: copy, verify, tag drift, canary | about 110 lines |
| `tests/lib/minio-image.env` | new: the pin | 5 lines |
| `tests/lib/minio-image.sh` | new: the pull and fallback | about 120 lines, half of it the header |
| `tests/lib/test_minio_image.sh` | new: the unit test | about 150 lines |
| `ci.yml`, `skyzfs-ci.yml` | run the unit test beside `test_apt_fallback.sh` | 1 line each |
| the 11 sites above other than `minio.sh` | a step that runs the script; the image becomes `skyzfs-minio:pinned` | about +4 -1 each |
| `tests/bench/minio.sh` | call the script in `up`; `IMAGE=` | about +3 -1 |
| `CLAUDE.md`, "Package mirrors" | a paragraph on the image's fallback | about 8 lines |

Two pull requests:

1. **The mirror workflow alone**, with the digest as a required input.
   It starts no rig. After it merges: dispatch it, make the package
   public, and confirm an anonymous pull by digest on amd64 and arm64.
2. **The rest.** It touches `tests/lib/` and the rigs' workflows, so it
   starts every rig whose paths name them (hours of runners). That is
   also the proof that each site gets its image through the script on a
   healthy day; then the canary with each planted fault.

## 5. Tests

**Unit test** (`tests/lib/test_minio_image.sh`, no network): a stand-in
`docker` first on `PATH` logs every call and answers `pull`, `image
inspect` and `tag` from a scenario. Cases: Docker Hub answers (one pull,
empty summary); Docker Hub fails with the 2026-12-16 text (mirror pulled,
summary and notice name it); both fail (exit 2, both reasons in the
summary); image already present (no pull); a pull that succeeds but
whose `RepoDigests` lack the pin (not tagged, next source tried); a
malformed pin (64). Every case asserts from the call log that there was
no `login`, no pull by tag and no `push`.

**Canary**, a job of the mirror workflow (dispatch only, input `images`
as `skyzfs-mirror-canary.yml`, the four images). Input `fault` plants
one fault per pin through the script's settings, as
`APT_FALLBACK_LOOKUP` does; each must show its line, and MinIO must
answer `/minio/health/live` where an image was got:

| fault | planted by | pin |
|---|---|---|
| none | | Docker Hub used, summary silent |
| hub | the upstream name set to `docker.io/pgsty/minio-absent` | mirror used, summary says so |
| mirror | the mirror set to a name that does not exist | Docker Hub used, summary silent |
| both | both of the above | exit 2, the rig's own error |
| digest | the pin set to `sha256:` and 64 zeros | no pull by tag, nothing tagged, exit 2 |
| stale | `skyzfs-minio:pinned` first tagged to a `FROM scratch` image built on the runner | the local tag is not trusted: pulled and tagged anew |
| tag | the tag drift check asked about `latest` | a notice, the job green |

The `hub` plant is a missing repository, not an auth failure; only the
unit test reproduces the 2026-12-16 text.

## 6. Not decided, and what I am unsure of

- Order of the sources: Docker Hub first (as here, upstream stays the
  source of truth) or the mirror first (no Docker Hub rate limits, and
  Docker Hub becomes the fallback). Same bytes either way.
- Whether `skopeo copy --preserve-digests` keeps the index byte for byte
  with its attestation manifests, and whether skopeo is on the 26.04
  images; the mirror workflow must check `sha256sum` of the raw index
  against the pin before it says done.
- Who may make the package public: an owner of the organization, once.
- The digest above is from Docker Hub's API, not from a pull here (no
  Docker daemon in this container); the first mirror run confirms it.
- Whether a fallback should also be counted somewhere (the summary only,
  for now).
