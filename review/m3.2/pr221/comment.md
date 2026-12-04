## Review of #221 (M3.2f) at 356ffda

**Verdict: one finding blocks the merge, F1.** One refusal that what the directory holds decides still comes after `place`: the file `remote` naming another place. That goes against the lead's ruling that this package carries, and the fix is a few lines in `look_here`. F2 is my answer to the question the description puts to the lead. It needs the lead's decision but does not block. F3 to F5 are low and do not block. CI: CI_LINE

Everything else this package was asked to do holds:
- N8: no record is put over another.
- N9, and the ruling's order for the look and the write unit.
- S14, S15 and S16.
- #217's S-1, S-2 and N-1.

Earlier behaviour is intact: the eleven-line record and the eight `--kill-at` steps are as before, and the cache rig's clone courses pass on this head on both images (below). Each plant in the description's table fails the tests it names. Three plants of mine survive: M6, M14 and M19 (table below).

### Defects

**F1 (blocks; low severity; sure, probes C and F). The look does not read `remote`, so a refusal the directory decides comes after the pin and the clone.**

Code: `bins/skyzfsd/src/commands.rs:630-643`, `:792-813` and `:1129-1153`.

A finished clone's directory holds three things: its record, its volume, and `remote`, which names the place it was cloned from. The run goes like this:
- `look_here` (`:998`) returns `Looked::Volume` without reading `remote`.
- `place` runs (`:631`).
- `remote` is compared only in `finish_found`. That comes after `same_as_placed`, and after `--manifest-out` is written.

I ran scratch tests in the commands' test module (not pushed). There are two outcomes:

- **Probe F: asked with another bucket that holds the source's snapshot but not the clone.**
  - `place` makes a new clone there and pins the snapshot.
  - `same_as_placed` then refuses it. A newly made clone's first commit always differs from the record's, because it carries `created_at_ms`.
  - The output:
    > DIR holds a record of the clone pg-clone of the snapshot t of pg-data (DIR/clone) that is not of the clone object storage holds now: it records commit 0303…, first commit 0909… and a manifest of 18 bytes, and object storage commit 0303…, first commit 0808… and a manifest of 18 bytes. Clone into another directory. Nothing was done in DIR. The clone volume pg-clone (…) in bucket other-bucket at http://127.0.0.1:9000 is in object storage, and the same command takes it again
  - This leaves a clone and a pin in the other bucket, and no command of this version removes them.
- **Probe C: asked with a place that finds a clone matching the record**, for example the same storage under another endpoint name.
  - `place` is asked, and `--manifest-out` is written.
  - Then it refuses with "DIR holds this clone's volume, but its place in object storage (DIR/remote) names …, not …. Nothing was done", plus the kept sentence (F3).

The directory holds `remote`, so under the ruling this refusal belongs before `place`. The code and the description both say it already is:
- The doc of `clone_with_blocks` (`:597-600`): "Everything decided from what the directory holds … is decided before `place`".
- The module doc (`:55-58` and `:88-92`): "Of the refusals that what the directory holds decides, only another clone's record put there after the look (a race) comes so late".
- The description lists two kinds of refusal after `place`. This is a third.

`a_finished_clone_run_again_is_done_and_another_place_is_refused` (`commands/tests.rs:1904`) gives it a `place` that finds, so it cannot see the order.

Fix:
- In `look_here`'s `Volume` arm, read `remote`. Refuse when it names a place other than the one asked, or cannot be read, before anything is placed.
- `finish_found` can keep its check, for a `remote` written in the meantime.
- Add a test with `not_placed`, as the other look refusals have.

**F2 (does not block; low; sure of the mechanism, probe B; the lead decides). My answer to the question for the lead: the second kind of refusal after `place` is acceptable only where `place` finds the clone, and the record does not ensure that.**

Code: `commands.rs:764-790` and `:844-847`, and `place` in `bins/skyzfsd/src/clone.rs`.

The description says "Such a record exists only because the command that wrote it had already placed this clone, so `place` finds it". That holds only when two things are true:
- the command is asked for the record's endpoint and bucket;
- the clone is still there.

The record names neither the endpoint nor the bucket, and `remote` is written last. So a directory whose command was cut off between its record and `remote` cannot tell.

Probe B:
- Setup: this clone's record, cut off at `Step::Record`, and a `place` that makes a new clone. In real use that is another bucket holding the source, or the clone removed by hand.
- `place` is asked once and makes the clone.
- `same_as_placed` refuses: the record has first commit 0909…, object storage 0808….
- The same command again is refused the same way. `place` now finds the clone it made, which is still not the record's.
- So the run leaves a clone and a pin, and its kept sentence is wrong (F3).

My view on the two cases:
- **`place` found an existing clone.** A refusal on what only object storage knows falls under "a conflict found late". This run added nothing.
- **`place` made one.** It does not fall under that ruling. It can be avoided without splitting `place` into a read and a pin:
  - Where the look found this clone's record (`Looked::Record` or `Looked::Volume`), `place` may only find.
  - If no head is under the name, refuse before `vacant` and the pin, with something like "DIR holds a record of the clone N, which object storage at E in B does not hold".
  - This never refuses a legitimate re-run, because the record is written only after `Step::Head`.
  - With it, every refusal after `place` except the race adds nothing to object storage.
  - Writing the endpoint and bucket into the record would also work, but it changes the record's format.

**F3 (does not block; low; sure, probes B, C and F). "The same command takes it again" is false on refusals that what DIR holds decides.**

Code: `commands.rs:623-624` and `with_kept` at `:944`.

The sentence is added to every refusal after `place`. It is true after a failure to write (the manifest, the volume, `remote`), because the same command then finishes. It is false in three cases, where the same command into DIR is refused again:
- `same_as_placed`'s refusal is repeated the same way (probes B and F).
- `finish_found`'s refusal of another place is repeated (probe C).
- After the race with another clone, the look refuses.

Each of these says "Clone into another directory" (the place refusal in probe C says only "Nothing was done"). A clone of the same name into another directory does take the clone, so the sentence should say that. For example: "…is in object storage, and a clone of it into another directory takes it". F1's fix removes one of the three cases.

**F4 (does not block; low; sure, probe A). The race refusal's advice is wrong when the other command is this same one.**

Code: `commands.rs:856-868`.

Two runs of the same command at once both look before either record lands, and the second to put its record is refused with: "another clone's record is now in DIR … another clone is being made into DIR at the same time. Clone into another directory".

But the record is this clone's own: the same name, source and snapshot, and the same first commit, since only one clone is made under the name.

Probe A: the same command run again into DIR ends Done, with "its volume on this node found as the same command left it". Following the advice instead makes a second volume of the same clone on this node.

Fix:
- On `AlreadyExists`, read the record.
- Where it is this clone's, say that the same command is running into DIR, and that running it again once that run ends takes the clone.
- Keep the present text for another clone's record.

**F5 (does not block; low; sure by Rust's rules, not compiled). `clone/record.rs` uses `rustix` with no `cfg`.**

Code: `bins/skyzfsd/src/clone/record.rs:268-271` and `:310-318`.

`skyzfsd` depends on `rustix` only on Linux: `bins/skyzfsd/Cargo.toml` lists it under `[target.'cfg(target_os = "linux")'.dependencies]`.

At the base, every product use of `rustix` is in a module gated on Linux: `serve`, `control::server`, `kill`, `record` and `clone::kill`. `main.rs` and `skyzfs-ublk-sys` keep a non-Linux path.

`clone::record` is not gated (`clone.rs:99`), so a non-Linux build of `skyzfsd` no longer resolves `rustix`. No CI job builds that. I could not cross-compile it here either: `ring` needs a macOS SDK to build.

Fix: gate `rename_noreplace` and `refuses_the_flag` on Linux, and use the `link(2)` path elsewhere. A hard link refuses an existing name on any POSIX system.

### A known residue (not made by this PR)

Two writers of `clone.new` at once happens when two clones into one DIR are both past the look. I checked it with a scratch test, probe E:
- One write's rename puts the other's bytes at `clone` and returns `Ok`.
- The other's rename then fails with `NotFound`, and is reported as a write failure.

The read-back after the volume catches it (`commands.rs:888-910`) and says so, which leaves a volume that its record does not name.

Two ways to close it (optional):
- A name per run, such as `clone.new.<local id>`, which the look accepts beside the record.
- `O_TMPFILE` with `linkat`.

Either one would also let the cleanup on `AlreadyExists` be unconditional (M6).

### Suggestions (none blocks)

1. **A missing parent (probe D).** `clone` into `missing/volume` is refused before `place`, which is right. But it says "is on a file system whose block size could not be read (No such file or directory)…", where the base said "its parent directory does not exist". `block_size_here` (`:927-940`) could say the latter when the parent is not there.
2. **Two plants survive that tests could catch.**
   - M14 (no write-unit check where the look found a record): a case in `a_write_unit_refusal_leaves_no_record` with a record cut off at `Step::Record` would catch it.
   - M6 (`clone.new` removed on `AlreadyExists` whatever it holds): a `write_with` test whose `noreplace` writes other bytes into `from` and returns `EEXIST` would catch it.
3. **`same_as_placed`'s message** (`:771-789`) names the commit, the first commit and the manifest's length, but not its hash. A mismatch in the hash alone prints two identical triples.
4. **The fallback's two steps.**
   - When `hard_link` succeeds and the following `remove_file` fails, the error is reported as "could not be written … No volume was made", although the record is in place. The re-run adopts it, so only the wording is wrong.
   - A crash between the two steps leaves `clone.new` as a second name of the record. That is harmless: `write` runs only where there is no record.
5. **Stale docs.**
   - `clone/record.rs:37-38`: "synced, renamed".
   - `clone/record.rs:43-46`: says the command finds its record "by all but its last line (`same_clone`)". It is now `names` at the look and `same_clone` after `place`.
   - `commands.rs:55-58`, `:88-92` and `:597-600`: see F1.
   - `crates/skyzfs-ublk/src/status.rs:179` (state 9) and `:549-550` still give "the store kept a committed cut" as the only reason the uploader stops, which S16's comment says is not the only one.
   - `commands.rs:32` repeats "makes it (its last component only, mode 0700);". This comes from the base.
6. **The description** says the clone course "is not re-run on this head by this PR". It is: the cache rig runs on this pull request (`bins/skyzfsd/**`) with clplain, clkill and clrefuse, and every one of their lines is ok on both images.
7. **For the testing session, not this PR.** `tests/kernel/clone_check.py`'s `kept_record` still reads "the re-run's but its local volume". With adoption, the local volume is the same as well, and the judge could require that. Its docstring (`:65-67`, "which the re-run makes anew") is stale.
8. **For the lead:** S-3 of #217 (the module doc of `row_codec.rs` claims more than this PR tests without node B's codec) stays open.

### The points asked

**(1) The order.**
- It is as stated: `look_here`, then `block_size_here` and `write_unit_on`, then `place`.
- Before `place` there are only reads: the record, `try_exists`, `read_dir`, `FsDir::new`, `Volume::read`, and `statfs` of the directory or of its parent. Nothing is made: P15 (the directory made to read its block size) fails five tests.
- The `not_placed` tests do fail on a wrong order. `not_placed` panics, and those tests have no `catch_unwind` (only `clone_cut_off_at` has one).
  - M16 (`place` called before each look refusal) fails three tests.
  - P5 (the write unit checked after `place`) fails one.
- No refusal before `place` leaves a file, a pin or a volume. The exception is F1, a refusal that should be before `place` and is not.

**(2) The refusals after `place`.**
- **The race** (`:856-868`) leaves:
  - the clone (made or found) and its pin;
  - `--manifest-out`, written;
  - the other clone's record, untouched (P1, P4 and M18 are caught);
  - `clone.new` removed, if it still holds this write's bytes;
  - DIR as the other run left it (`in_directory` removes only a directory it made, and only when it is empty).

  The advice is right for another clone: the same command into another directory finds the clone and makes its volume. It is wrong for this same clone (F4), and the kept sentence is ambiguous (F3).
- **`same_as_placed`** (`:764`) leaves the clone and its pin, nothing in DIR, and `--manifest-out` not written (P17a and P17b are caught). That is acceptable where `place` found the clone, but not where it made one (F2). The same command into DIR is refused again (F3).
- **The author's question to the lead:** see F2.

**(3) `record::write`.**
- **`renameat2`.**
  - It is `rustix::fs::renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)`, on paths joined to `dir`.
  - `EEXIST` comes back as `AlreadyExists`.
  - `EINVAL`, `ENOSYS` and `EOPNOTSUPP` take the fallback (P2 and M7 are caught).
  - Any other error is returned and leaves `clone.new`, which the next write truncates and the look accepts (`BESIDE`).
- **The `link(2)` fallback.**
  - A link refuses an existing name atomically, so the rule holds on this path too. It takes two steps, though (suggestion 4).
  - Where `NOREPLACE` does work but the fallback is taken anyway (an `ENOSYS` from a seccomp filter, for example), the result is the same.
  - A file system without hard links refuses the clone, as documented.
- **`clone.new` cleanup.**
  - On success, the rename or the unlink removes it.
  - On `AlreadyExists`, it is removed only where it still holds this write's bytes. P4 is caught; M6 survives, and only concurrency shows it.
  - On any other error, and on a crash, it is left, which is harmless as above.
- **fsync.**
  - The file is synced before it is put (`:290`), and the directory after (`:306`), on both paths.
  - The directory is synced again when a record from a cut-off run is adopted, so that record is durable before the volume.
  - M19 (no directory sync) survives; only a crash can show it.
- **The same clone on every field (N8).**
  - `names` compares the volume, the source and the snapshot at the look.
  - `same_clone`, after `place`, compares every field but `local` by struct update, so a field added later is compared too.
  - The read-back compares the whole record (P6 is caught; S14).
- **Two clone processes into one DIR.**
  - Different clones: the second is refused at the look or at the put (`a_second_clone_into_the_directory_keeps_its_record`).
  - The same clone: F4.
  - Both adopting one record from a cut-off run: the store's lock refuses one of them (from reading the code; not probed).
  - The shared `clone.new` name: the residue above.

### #217's suggestions, and earlier behaviour

- **S-1.** P10 (the commit's halves swapped on write) and M20 (the commit reversed) each fail `a_row_of_each_version_is_these_bytes` and `every_row_of_the_set_is_written_and_read_as_laid_out` in `row_codec.rs`, and three unit tests in `row.rs`.
- **S-2.** P11 (`[0, 2]` read as version 2) and M21 (`[0, 3]` read as 3) fail `what_is_read_and_what_is_refused_is_the_tables_at_every_length`.
- **N-1**, from reading the code: the messages name the filler, the version, the cut, the commit and the token.
- **S15:** P9 fails the new cache test. **S16:** P12 fails `status_prints_the_uploader`.
- **The record** is still version 1 with eleven lines; `encode` is unchanged.
- **The cache rig's clkill** shows:
  - the eight steps (`kill_steps`);
  - every `left_STEP` as before;
  - `kept_record`, and `kept_volume` with the local volume taken back.

### Plants

Each plant was applied alone and then restored, and the worktree was clean afterwards. The suites were `skyzfsd --features test-hooks --lib`, `skyzfs-upload`, and `skyzfs-ublk --lib`; P10 and M20 also ran against `row_codec` alone.

| plant | result | caught by |
|---|---|---|
| P1 the record put with a plain rename | caught | `a_record_is_not_put_over_another_clones`, `a_second_clone_into_the_directory_keeps_its_record` |
| P2 the flag's refusal not recognised | caught | `without_the_flag_a_hard_link_puts_the_record_or_refuses` |
| P3 the link keeps `clone.new` | caught | the same |
| P4 `clone.new` kept on `AlreadyExists` | caught | three tests |
| P5 the write unit checked after `place` | caught | `a_write_unit_refusal_leaves_no_record` |
| P6 the read-back compares the clone only | caught | `a_record_written_over_as_the_volume_is_made_is_refused` |
| P7 a cut-off record's id not taken | caught | the cut-off test |
| P8 a cut-off record written again | caught | the cut-off test |
| P9 `on_head` with no compare of head | caught | `a_row_that_names_the_pending_cut_under_an_older_head_is_not_heads` |
| P10 the commit's halves swapped on write | caught | two `row_codec` tests, three `row` unit tests |
| P11 `[0, 2]` read as version 2 | caught | `what_is_read_and_what_is_refused_is_the_tables_at_every_length` |
| P12 the old text for an empty reason | caught | `status_prints_the_uploader` |
| P13 `Record::names` always true | caught | `what_this_clone_did_not_leave_here_is_refused_and_left` |
| P15 the directory made to read its block size | caught | five tests |
| P16 `same_as_placed` always takes | caught | `a_record_of_this_clone_that_object_storage_does_not_hold_is_refused` |
| P17a, P17b the manifest before the compare (record, volume) | caught | the same |
| P18 the race's refusal says nothing of the pin | caught | `a_second_clone_into_the_directory_keeps_its_record` |
| M1 the block size never of the parent | caught | thirteen tests |
| M2 the block size always of the parent | caught | `a_write_unit_refusal_leaves_no_record` |
| M3 stranger files not looked at | caught | `a_directory_of_somebody_else_is_refused_before_the_record` |
| M4 a found volume's record not compared | caught | `a_record_of_this_clone_that_object_storage_does_not_hold_is_refused` |
| M6 `clone.new` removed whatever it holds | **survives** | (concurrency only; suggestion 2) |
| M7 `EOPNOTSUPP` not a refusal of the flag | caught | `without_the_flag_a_hard_link_puts_the_record_or_refuses` |
| M9 the race said as a write failure | caught | `a_second_clone_into_the_directory_keeps_its_record` |
| M11 the volume's id not compared | caught | `a_record_written_over_as_the_volume_is_made_is_refused` |
| M12 the volume's policy not compared | caught | `what_this_clone_did_not_leave_here_is_refused_and_left` |
| M13 a found volume's size not compared | caught | the same |
| M14 no write-unit check where the look found a record | **survives** | (suggestion 2) |
| M16 `place` called before each look refusal | caught | three tests |
| M18 `renameat2` with no flag | caught | `a_record_is_not_put_over_another_clones`, `a_second_clone_into_the_directory_keeps_its_record` |
| M19 no directory sync after the record | **survives** | (only a crash shows it) |
| M20 the commit reversed on write | caught | two `row_codec` tests, three `row` unit tests |
| M21 `[0, 3]` read as version 3 | caught | `what_is_read_and_what_is_refused_is_the_tables_at_every_length` |

### Gates at 356ffda (rustc and clippy 1.100.1, current stable)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --all-targets -- -D warnings`: clean for `skyzfsd` (plain, and with `test-hooks`), `skyzfs-upload` and `skyzfs-ublk`.
- Tests, all with 0 failed:
  - `skyzfsd` with `test-hooks`: 266 passed.
  - `skyzfsd` plain: 207 passed.
  - `skyzfs-upload`: 246 passed.
  - `skyzfs-ublk`: 168 passed.
- `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps`: clean for `skyzfsd` (plain, and with `test-hooks`), `skyzfs-upload` and `skyzfs-ublk`.
- `tests/kernel/` is not touched, so I did not run shellcheck or the Python suites.
- The merge of the tip 22fe7f6 is mechanical: `git diff 07a803c 356ffda` equals `git diff 40c399b 22fe7f6`. 22fe7f6 is still the tip of `zfs-topology`.

### CI at 356ffda

CI_TABLE

Codex had posted no comments or reviews when this was written.

---
_Generated by [Claude Code](https://claude.ai/code)_
