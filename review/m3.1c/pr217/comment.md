## Review of #217 (the uploader's side of the cross-test of the 82-byte row) at 00d8cf5

Head `00d8cf5` on `skyzfs-coding`, one commit on `ea25fd3`, which is the tip of `zfs-topology` now. The diff is one new file, `crates/skyzfs-upload/tests/row_codec.rs` (+244). Before I read the description I read the codec (`crates/skyzfs-upload/src/row.rs`), node B's (`bins/skyzfs-nodeb/src/main.rs`, `decode_row` at `:411`, `encode_row` at `:446`) and node B's cross-test (`the_row_codec_is_the_uploaders`, `:1411`).

### Verdict

**I found no defect. Nothing here blocks the merge.**

- The expected bytes are independent of `row::encode`. `a_row_of_each_version_is_these_bytes` writes all three rows out byte by byte. `by_hand` is a second encoder, written apart from `row.rs`, and the literal rows pin it.
- The read/refuse table is written from the format, not from the crate's constants: 34, 66 and 82 are literals in `expected`. It checks the reason for each refusal (`Version(v)` or `Length(n)`), and the set of readable pairs is closed at the end (`[(1, 34), (2, 66), (3, 82)]`).
- 23 of the 26 plants I made in `row.rs` are caught by this file. That includes the description's 8, with the same tests catching them. The three that survive point at two thin spots in the fixtures (S-1, S-2).
- I ran node B's codec and the uploader's together, on version 3 and on this file's table. The two agree (S-3). That test is scratch and is not in this PR.
- The gates are green. CI: see the end.

### Suggestions (none blocks the merge)

**S-1 (low; sure). Every commit in the file reads the same with its two 16-byte halves swapped, so this file does not pin the commit's byte order.**

- The literal rows use `b"0123456789abcdef0123456789abcdef"` (`row_codec.rs:113`, `:121`, `:125`): the same 16 bytes twice.
- `COMMITS` (`:47`) is that string, `[0u8; 32]` and `[0xab; 32]`.
- So a codec that writes or reads the commit as `34..50` and `50..66` in the wrong order gives the same bytes and the same `Named`.

My plants m23 (the halves swapped on read) and m24 (swapped on write) survive all five tests here. Only `row.rs`'s own unit tests catch them, because their `COMMIT` is `0x20..=0x3f`.

The doc at `:31-33` says the extra cut's fields "differ in every byte, so that a field read at the wrong offset or the wrong byte order shows". That is true of the cut and not of the commit.

Node B's cross-test takes the same three commits, so it cannot see this either. (A half swap planted in node B's `decode_row` is caught by node B's `the_guard_holds_the_row_as_read_in_either_version`.)

Fix: use 32 distinct bytes in the literal rows, for example `b"0123456789abcdefghijklmnopqrstuv"`, and add the same value to `COMMITS`.

**S-2 (low; sure). `VERSIONS` has version 1 written big endian (0x0100), but not versions 2 and 3 (0x0200, 0x0300).**

My plant m16 survives this file and every other test of the crate. It makes `decode` also take the bytes `[0, 2]` and `[0, 3]` as versions 2 and 3, which a reader that accepts either byte order would do.

- With 0x0200 and 0x0300 in the set, the table expects `Version(512)` and `Version(768)` at 66 and 82 bytes, so m16 would fail there.
- A reader that reads only big endian is already caught: m4 fails four of the five tests.
- So the gap is narrow. It is still two entries short of what the module doc says (`:20-22`).

Add 0x0200 and 0x0300, and 0x0400 for symmetry, to `VERSIONS` (`:56`).

**S-3 (scope, for the lead; sure). This PR alone does not cross-test version 3 between the two codecs.**

Nothing in this file calls node B. At the base, node B's `the_row_codec_is_the_uploaders`:

- round-trips versions 1 and 2 only;
- compares refusals for lengths up to 80 (`main.rs:1470`).

So no test yet puts an 82-byte row through both codecs. The description says node B's side is the testing session's, and that is the agreed split.

The module doc over-claims until then (`row_codec.rs:4-9`): "a change on either side shows as a difference from the same fixed bytes". A change on node B's side shows nowhere today. I would say instead that node B's side is to hold its codec to the same bytes and the same table.

**It passes today.** In my worktree I added a test to node B's tests that does three things:

- reads this file's literal version-3 row with `decode_row` and writes it back with `encode_row`;
- round-trips all 45 (cut, commit, token) combinations of this file's sets through `row::encode_with`, then `decode_row`, then `encode_row`, then `row::decode`;
- compares `decode_row(b).is_some()` with `row::decode(b).is_ok()`, and the fields wherever both read, for 17 versions (0 to 5, 0x0100 to 0x0103, 0x0200, 0x0201, 0x0300, 0x0302, 0x0400, 0xff03, 0xffff), every length from 0 to 130, and three fillers. That is 6681 cases.

It passed with no difference. I then took the test back out.

For node B's side, a note: it has `skyzfs-upload` as a dev-dependency. Calling `row::encode_with` and `row::decode` there is a stronger cross-test than copying this file's literals, because it compares the codecs themselves and not two copies of one layout.

**N-1 (nit). Failure messages.**

- The table loop names the version and the length (`:210`) but not the filler. A failure on the `0xff` filler reads the same as one on node B's filler.
- `every_row_of_the_set_is_written_and_read_as_laid_out` has no messages. The printed `Named` identifies the cut, commit and token, which is enough for the decode asserts. On an `encode` mismatch, though, the two byte vectors are all you get.

**N-2 (nit, description).** "No rig is triggered by a test file of `skyzfs-upload`" is not so. The workflows of the agent, cache, cut-daemon, publish and restore rigs all filter on `crates/skyzfs-upload/`, and all five ran at this head.

### The points asked

**1. Are the expected bytes independent of `row.rs`?**

Yes.

- **The literal rows** (`:115-128`) set out the state as ASCII, the number as `08 07 … 01` and the group as `18 17 … 11` (little endian, written out), then the commit and the token as literals. The version bytes are `[1, 0]`, `[2, 0]` and `[3, 0]`.
- **What they pin:** offsets, field order, the token at 66..82, and the endianness of the version, the number and the group. Every plant that moves one of these (m2, m3, m4, m5, m13, m14, m19, m20, m21, m22, d4, d7) fails `a_row_of_each_version_is_these_bytes`, apart from the swapped halves of the commit (S-1).
- **`by_hand`** (`:61`) has the same shape as `encode_with`, but it is separate code and does not call the crate. Its layout is held to the literal rows, through the same version 2 and 3 the literal test checks.
- **The table** (`expected`, `:83`) names 34, 66 and 82 as literals. `the_lengths_are_the_tables` holds the exported constants to them.
- **The source of the layout.** These bytes come from `row.rs`'s module table. That table and node B's doc comment (`main.rs:384-390`) are the only places the version-3 layout is written down. The design document and the implementation notes do not give it. For the lead: one line in the notes would give both codecs a reference outside the code.

**2. Does the version/length set miss a reader's mistake?**

Lengths 0 to 100 with 12 versions and two fillers cover these cases:

- a version 3 row at 66, 81 or 83 bytes;
- a version 2 row at 82;
- trailing bytes after any version;
- a version 1 row with a commit and a token (`:240-243`, refused at 82 and at 66);
- version 4 at every length;
- `u16::MAX`;
- one-byte versions (0x0101, 0x0102, 0x0103);
- 0 and 1 bytes;
- the short-input panic (m15).

The all-zero token is in `TOKENS`. m11, which reads an all-zero token as none, is caught by this file only: no unit test in `row.rs` sees it. Two tokens that straddle a boundary (m2 at 65..81, m20 at 50..66) are caught.

What is missing is 0x0200 and 0x0300 (S-2).

The versions are listed by hand and the lengths are generated. A table failure names the version (in hex) and the length.

Node B's table and this one agree on the union of the two sets and more (S-3). Node B's table compares only read or not read; this one also checks the reason.

**3. Plants.**

Each plant went into `row.rs` alone. I ran `cargo test -p skyzfs-upload --test row_codec`, and the crate's unit tests in `row::` alongside. Then I restored the file. The description's P1 to P8 are m17, m9, m2, d4, m12, m10, d7 and m18 here, and each is caught by the tests the description names.

| Plant | This file | `row.rs` units |
|---|---|---|
| m1 length checked before version | the table | 1 fails |
| m2 token at 65..81 (P3) | each-version, every-row | 1 |
| m3 token 17 bytes, version 3 at 83 | 4 tests | 2 |
| m4 version read big endian | 4 tests | 6 |
| m5 version written big endian | 3 tests | 7 |
| m6 version 3 read at 66 bytes, no token | not-another-version, the table | 1 |
| m7 version 4 read as version 3 | the table | 1 |
| m8 trailing bytes ignored | not-another-version, the table | 2 |
| m9 version from its low byte (P2) | the table | 1 |
| m10 token dropped on read (P6) | each-version, every-row | 1 |
| m11 an all-zero token read as none | every-row | **0** |
| m12 a row with a token tagged version 2 (P5) | 3 tests | 3 |
| m13 token written before the commit | each-version, every-row | 2 |
| m14 number read big endian | each-version, every-row | 4 |
| m15 `bytes[0], bytes[1]` (panics when short) | the table | 1 |
| **m16 `[0,2]` and `[0,3]` also read as 2 and 3** | **survives** | **0** (S-2) |
| m17 version 3 read as a prefix of a longer row (P1) | the table | 1 |
| m18 version 1 read at 66 bytes (P8) | not-another-version, the table | 1 |
| m19 number and group swapped on read | each-version, every-row | 4 |
| m20 token at 50..66 | each-version, every-row | 1 |
| m21 group written big endian | each-version, every-row | 4 |
| m22 state read at 3..19 | each-version, every-row | 4 |
| **m23 the commit's halves swapped on read** | **survives** | 2 (S-1) |
| **m24 the commit's halves swapped on write** | **survives** | 3 (S-1) |
| d4 version 3 of 81 bytes (P4) | 4 tests, all but not-another-version | 2 |
| d7 number written big endian (P7) | each-version, every-row | 4 |

**4. Is the test deterministic, fast and plain?**

- It is deterministic: fixed sets, no randomness, no I/O.
- It takes 0.00 s.
- It needs no feature, kernel or network.
- Plain `cargo test -p skyzfs-upload` picks it up: `tests/` is discovered automatically, and `autotests` is not set.

### Gates (rustc 1.100.1, after `rustup update stable`)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy -p skyzfs-upload --all-targets -- -D warnings`: clean.
- `cargo test -p skyzfs-upload`: 240 unit and integration tests passed, 0 failed. The new file's share is 5 passed.
- `cargo test -p skyzfs-nodeb`: 39 passed.
- `RUSTDOCFLAGS="-D warnings" cargo doc -p skyzfs-upload --no-deps`: clean.

### CI at 00d8cf5

Complete: 45 check runs succeeded and 1 was skipped ("Publish badges"), across ten workflows. I read the jobs' logs, not the colour.

- **`ci` and `skyzfs-ci` (`test`, `unit-arm64`, `lint`) and `coverage`.** Each test job runs `tests/row_codec.rs` with its 5 tests passing, on amd64 and arm64. No test binary failed.
- **The rigs that `crates/skyzfs-upload/` triggers** (N-2) each end with `done: worst exit 0`:
  - the cut-daemon rig, its three jobs;
  - the cache rig, on amd64 and arm64;
  - the publish rig;
  - the restore rig, on amd64 and arm64;
  - the agent rig, all ten courses.
- **The rigs say nothing about this file.** It adds no product code, so these runs show only that the base is still green with it.

Codex had posted nothing on the pull request when I wrote this.

---
_Generated by [Claude Code](https://claude.ai/code)_
