//! What `skyzfsd status` reads: a small file the serving daemon keeps
//! under the volume's directory in the run directory, and the report
//! made from it, the attachment record, the device's note and the
//! kernel's word on the device. `status` opens nothing else: not the
//! store, and no channel to the daemon.
//!
//! # The file
//!
//! [`STATUS`] under the volume's run directory
//! ([`records::volume_run_dir`](crate::records::volume_run_dir)). 2520
//! bytes, little endian. It is replaced whole (made under another name
//! and renamed) and never synced.
//!
//! The file has no checksum. It is replaced whole by a rename, lives
//! on a memory file system for one boot, and is read only if its
//! length and its magic are exactly a version's: a torn or foreign
//! file is read as no status, and a damaged counter would mislead a
//! reader of `status` and nothing else. The failure note
//! ([`records`](crate::records)) is kept the same way.
//!
//! This is the file's thirty-third version (design §5.2, "An import that
//! goes back is known by what it reads"). It appends four counters of 8
//! bytes from 2488 to 2520: the states whose first uberblock this daemon
//! counted as following an import that went back, by why (`cut_back_*`).
//! Nothing else is moved. The thirty-second (`SKYZST32`, 2488 bytes) and
//! every version back to the eighth are still read, with the four as
//! absent, and `status` prints their lines only for a file of this
//! version.
//!
//! The thirty-second version (M4.5f, the encryption in
//! the daemon; `docs/skyzfs-m4-encryption-daemon-plan.md` §1.12). It
//! appended twenty fields of 8 bytes from 2328 to 2488: whether the volume
//! is encrypted and its key's id, the bytes encryption added to what was
//! PUT, the authentication failures by kind, the refs mark's figures
//! (`refs_*`, which step f4 of the plan fills and which read 0 until it),
//! `sb.copy`'s generation and step 8's refusal, whether the start ran its
//! KDF without the node's lock, the segment ids found reused, the walks
//! that met a commit not found, and the `accept-refs` answers refused.
//! Every one is 0 on a plain volume. Nothing else was moved; the uploader
//! gained two states, `sb_refused` (12) and `refs_refused` (13). The
//! thirty-first (`SKYZST31`, 2328 bytes) and every version back to the
//! eighth are still read, with the twenty as absent, and `status` prints
//! their lines only for a file of the thirty-second version on.
//!
//! The thirty-first version (M4.4, garbage collection;
//! `docs/skyzfs-m4-gc-design.md` §7, what the soak records per sweep).
//! It appended thirty-five fields of 8 bytes from 2048 to 2328: the
//! uploader's sweeps since this daemon started serving, and the last
//! sweep's figures (`sweep_*`, `sweeps*`). Nothing else was moved. The
//! thirtieth (`SKYZST30`, 2048 bytes) and every version back to the
//! eighth are still read, with the sweeps as absent, and `status`
//! prints their lines only for a file of the thirty-first version on.
//!
//! The thirtieth version (M4.2, discard tracking;
//! `docs/skyzfs-m4-discard-plan.md`, "Status and how the harness sees
//! it"). It puts the uploader's blocks of discards whose read was saved
//! (`upload_discard_saved_blocks`) in the twenty-ninth's reserved slot
//! (1936), and appends four counters of 8 bytes from 2016 to 2048: the
//! uploader's holes over committed content (`upload_discard_holes`),
//! and the store's discards applied (`discard_ops`), blocks noted
//! (`discard_blocks`) and whole cuts its start's rewind check marked
//! (`discard_start_whole`). Nothing else is moved. The discard bits
//! live in memory only: a restart forgets them, and a held cut taken up
//! then carries the content of the blocks it had held as discarded. A
//! `cache` volume notes no discard, and its three counts of blocks read
//! 0. The twenty-ninth (`SKYZST29`, 2016 bytes) and every version back
//! to the eighth are still read, with the five as absent, and `status`
//! prints their lines only for a file of this version.
//!
//! The twenty-ninth version (M4.1, the bytes PUT;
//! `docs/skyzfs-m4-metrics-plan.md` §2). It adds, after the
//! twenty-eighth's last field (`held_max`, 1808), twenty-five counters
//! of 8 bytes from 1816 to 2016: the bytes offered to object storage by
//! kind (`put_bytes_*`), the committed cuts' bytes by kind
//! (`committed_bytes_*`), the bytes of earlier copies and lost races
//! (`lost_resent_bytes`), of attempts that ended before their commit
//! (`lost_cut_bytes`) and of attempts abandoned (`abandoned_bytes`, 0 in
//! the driver as built: a tripwire), the lease's and the publishes' bytes
//! (`not_a_cut_*`), a reserved slot (0, read by nothing), the SDK's
//! resends (`put_bytes_sdk_extra_*`)
//! and how they are counted (`put_sdk_interceptor`), and, sampled, the
//! last committed cut and its bytes (`last_cut`, `last_cut_bytes_*`).
//! Nothing is dropped or moved. The length is 2016, not 2008: the ninth
//! version (`SKYZSTA9`) is 2008 bytes and is still read, and the decoder
//! matches on the magic and the length together. The twenty-eighth
//! (`SKYZST28`, 1816 bytes) and every version back to the eighth are
//! still read, with the twenty-five as absent, and `status` prints their
//! lines (after `held_max`) only for a file of this version. A volume that
//! does not upload writes them as 0.
//!
//! The twenty-eighth version (M3.9's preparation) added, after the twenty-seventh's fields, at the end of a `cache`
//! volume's part, the blocks a fill that met ENOSPC passed through
//! (`cache_enospc_passed`, offset 1760) and the reads answered from
//! them, the kernel's (`cache_enospc_reads`, 1768) and the channel's
//! (`cache_enospc_channel_reads`, 1776), none of them in the scrub's
//! `cache_passed`; and G2's figures: the longest a write was held
//! (`cache_held_longest_ms`, 1784), the bytes of the fetches under way
//! now and the most at once (`cache_fetching_bytes`, 1792,
//! `cache_fetching_bytes_max`, 1800); and after the part, the most
//! requests fetched and not committed at once (`held_max`, 1808, the
//! pump's, beside `held` at 104). Nothing was dropped or moved. The
//! twenty-seventh (`SKYZST27`, 1760 bytes), the twenty-sixth, the
//! twenty-fifth and the twenty-fourth are still read, with the seven
//! as 0, and `status` prints the six `cache_` lines as 0 for them and
//! no `held_max` line.
//!
//! The twenty-seventh version (M3.7, hydration) added,
//! after the twenty-sixth's fields, at the end of a `cache`
//! volume's part, hydration and promotion (`serve --hydrate`): where it
//! stands (`cache_hydrate`, offset 1704), what holds the walk
//! (`cache_hydrate_hold`, 1712), its rate (`cache_hydrate_rate`, 1720),
//! the blocks local of the volume's (`cache_hydrated`, 1728, of
//! `cache_hydrate_total`, 1736), and the blocks the walk asked for and
//! filled since this daemon started serving (`cache_hydrate_fetched`,
//! 1744, `cache_hydrate_filled`, 1752). Nothing was dropped or moved.
//! The twenty-sixth (`SKYZST26`, 1704 bytes), the twenty-fifth and the
//! twenty-fourth are still read, with the seven as 0 (`idle`, `none`),
//! and `status` prints the seven lines so for them. A reader of an
//! earlier version refuses a file of a later one by its magic.
//!
//! The twenty-sixth version (M3.8, step 6b) added,
//! after the twenty-fifth's fields, at the end of a `cache` volume's
//! part, N3's "whether a scrub is passed through": 1 while the agent
//! has said that a scrub runs (`cache_scrub`, offset 1680), and the
//! blocks fetched and not stored while one did, since this daemon
//! started serving (`cache_passed`, offset 1688), and the times the
//! pass-through ended because no `scrub running=yes` came for 90 s
//! (`cache_scrub_expired`, offset 1696; the lead's ruling on step 6b).
//! The design note's status table had no slot for it, so it takes a
//! new version. Nothing is dropped or moved. The twenty-fifth
//! (`SKYZST25`, 1680 bytes) and the twenty-fourth are still read, with
//! the three as 0, and `status` prints the three lines as 0 for them.
//!
//! The twenty-fifth version (M3.8, step 4c) added,
//! after the twenty-fourth's fields, at the end of a `cache` volume's
//! part, eviction's running totals: the chunks evicted since this
//! daemon started serving (`cache_evicted`, offset 1664) and the passes
//! run (`cache_passes`, offset 1672). Nothing is dropped or moved: the
//! part still begins at 1472, and every field of the twenty-fourth keeps
//! its place and its key. The twenty-fourth (`SKYZST24`, 1664 bytes) is
//! still read, with both as 0, and `status` prints both lines as 0 for
//! it.
//!
//! The twenty-fourth version (M3.8, step 2) added,
//! after the twenty-third's fields, a `cache` volume's part (offset
//! 1472): N3's count of what the volume holds on flash, by kind; the
//! bound, `zfs_dirty_data_max` now, the floor, whether the bound is
//! under the least bound with it, the overshoot, the most overshoot
//! and the reserve; the held writes and the free space (step 3, on
//! both policies); the figures of eviction and of the fallback, which
//! later steps of M3.8 build and which this version writes as zeros;
//! and the figures of
//! the present map and the fetch the store kept already. Nothing is
//! dropped or moved. The twenty-third (`SKYZST23`, 1472 bytes) is still
//! read, without the part, and `status` prints none of its lines for
//! it.
//!
//! The twenty-third version (M3.1c) added, after the
//! twenty-second's fields, the times a `cache` volume's base was
//! advanced (`upload_bases_advanced`) and whether its eviction may go on
//! (`upload_eviction`), and a state of the uploader and a word of its
//! check: a `cache` volume's head does not descend from its base
//! (`no_descent`). Nothing is dropped or moved. The twenty-second
//! (`SKYZST22`, 1456 bytes) is still read, without the two fields, and
//! `status` prints neither line for it. A reader of an earlier version
//! refuses the file by its magic, so it never meets the new words.
//!
//! The twenty-second version (M3.1b) added, after the
//! twenty-first's fields, the requests a stop left unanswered when its
//! limit had passed (`stop_forced`, `stop_left`). Nothing is dropped or
//! moved. The twenty-first (`SKYZST21`, 1448 bytes) is still read,
//! without it, and `status` prints neither line for it.
//!
//! The twenty-first version added, after the
//! twentieth's fields, the requests the channel dropped, not handled,
//! because their client had hung up by the time they were read whole
//! (`control_hung_up`). Nothing is dropped or moved. The twentieth
//! (`SKYZST20`, 1440 bytes) is still read, without it or the stop's,
//! and `status` prints no `control_hung_up` for it.
//!
//! The twentieth version (M2.7b-2) added, after the
//! nineteenth's fields, the retires the uploader answered for the
//! agent's retention: `snap/<t>` retired, gone already, or naming
//! another commit. Nothing is dropped or moved. The nineteenth
//! (`SKYZST19`, 1416 bytes) is still read, without them or the requests
//! dropped.
//!
//! The nineteenth version (M2.4f) added, after the
//! eighteenth's fields, the uploader's whole cuts that went before their
//! commit, and a state of the uploader: waiting after one of them. A
//! reader of an earlier version refuses the file by its magic, so it
//! never meets the state; a reader of `status`'s text meets a new word,
//! `whole_lost`. Nothing is dropped or moved. The eighteenth
//! (`SKYZST18`, 1408 bytes) is still read, without the count.
//!
//! The eighteenth version (M2.5-2) added, after the
//! seventeenth's fields, the uploader's cuts not offered for a publish,
//! its publishes (the requests accepted, published, found, refused,
//! expired and withdrawn, those pending and the oldest of them, and the
//! last published or found), and the daemon's channel (whether it
//! answers through the uploader, refuses every request, or could not be
//! made, and its counts). Nothing is dropped or moved. The seventeenth
//! (`SKYZST17`, 1032 bytes) is still read, without them.
//!
//! The seventeenth version (M2.4e) added, after the
//! sixteenth's fields, the image's holes as the cut state holds them
//! (whether the set holds or was dropped, and its hole chunks) and the
//! uploader's blocks written as zeros with nothing read. Nothing is
//! dropped or moved. The sixteenth (`SKYZST16`, 1008 bytes) is still
//! read, without them.
//!
//! The sixteenth version (M2.4d) added, after the
//! fifteenth's fields, whether the intent map's header is synced at each
//! release (on unless `serve --no-intent-header-sync`; off unless
//! `serve --intent-header-sync` before Q7) and the syncs begun for a
//! header with no write waiting, with their time. Nothing is dropped or
//! moved. The fifteenth (`SKYZST15`, 976 bytes) is still read, without
//! them.
//!
//! The fifteenth version (M2.4c) added the uploader
//! after the fourteenth's fields: what it is doing, the volume's lease,
//! the driver's figures, its last check and the rule of the last cut
//! uploaded, and three short texts (why it waits or has no lease, the
//! lease's holder, the last error on object storage). A daemon that does
//! not upload writes them as zeros (`upload_state` off). After the texts
//! it adds one figure of the held cuts, the cuts replaced before their
//! upload (`cuts_replaced`), which a reader of an older file does not
//! get. Nothing is dropped or moved. The fourteenth (`SKYZST14`, 424 bytes) is still
//! read, without the uploader.
//!
//! The fourteenth version (M2.3b) added the intent
//! map after the thirteenth's fields: what the start did with the map,
//! the size of a region, the regions, those named now and those the
//! start's map named, the map's syncs on the write path with their
//! time, and the requests that waited for one. Nothing is dropped or
//! moved. The thirteenth (`SKYZST13`, 352
//! bytes) is still read, without the intent map or the uploader.
//!
//! The thirteenth version (M2.2b) added the held cuts after the
//! twelfth's fields: whether the store holds cuts and what its start
//! did with their state, how many are held, the bytes their copies
//! take, the bound, and the cuts abandoned at it. The twelfth
//! (`SKYZST12`, 312 bytes) is still read, without the held cuts.
//!
//! The twelfth version (M2.1b) added whether the
//! newest cut opens as itself (design §5.2), after the eleventh's
//! fields (M2.1). It drops the eleventh's four fields of the pump's
//! time from a completion being ready in the store to the pump taking
//! it (the eleventh's offset 216, 32 bytes, printed as
//! `pump_taken_*`): only the log store said when a completion was
//! ready, and since it was removed they were 0. The in-place store
//! completes a request on the pump's own thread
//! ([`PumpTiming::read_to_commit`]). So the eleventh's fields after the
//! pump's times lie 32 bytes earlier here. The eleventh dropped
//! the fields that only the log store filled, which the tenth still
//! carried as zeros after the log store was removed (M1.3t): the log's
//! length, its checkpoint steps and syncs, what a start replayed and
//! recovered beyond what was acknowledged, the store's worker's and
//! reader's times, the hint that started writeback early, the syncs by
//! kind, and the record of the acknowledged position; and it added the
//! count of cuts and the newest cut's group.
//!
//! The eleventh (`SKYZST11`, 336 bytes) is still read, without whether
//! the newest cut opens as itself: up to the pump's times its fields
//! lie at this version's places, its four fields of the time to the
//! taking are not read, and its later fields lie 32 bytes later than
//! here. So are the tenth (`SKYZST10`, 2032 bytes), the ninth
//! (`SKYZSTA9`, 2008 bytes) and the eighth (`SKYZSTA8`, 1960 bytes):
//! what this version keeps lies at the same places in all three, the
//! ninth has nothing of the commands the driver ended otherwise than OK
//! (from offset 2008 of the tenth), and the eighth nothing of the I/O
//! threads' queue (from offset 1960). None of them has cuts, and their
//! time to the taking is not read either. A file of an older version,
//! from a daemon before M1.3m, is read as no status.
//!
//! | Offset | Bytes | Field |
//! |---|---|---|
//! | 0 | 8 | magic `SKYZST33` |
//! | 8 | 4 | the daemon's process id |
//! | 12 | 2 | queues |
//! | 14 | 2 | depth of each queue |
//! | 16 | 16 | the boot it was written in |
//! | 32 | 16 | the store's identity |
//! | 48 | 8 | when it was written: milliseconds since boot |
//! | 56 | 8 | reads committed |
//! | 64 | 8 | writes committed |
//! | 72 | 8 | flushes committed |
//! | 80 | 8 | discards committed |
//! | 88 | 8 | write-zeroes committed |
//! | 96 | 8 | requests refused by the translation |
//! | 104 | 8 | `held`: requests fetched and not committed yet |
//! | 112 | 8 | writes of this file that failed |
//! | 120 | 8 | `first_write_copies`: first writes of a tag that were copied from the transport's own buffer since this daemon started serving (at most the depth) |
//! | 128 | 8 | `start_ms`: how long this daemon's start took until the device served |
//! | 136 | 8 | `zeroes_applied`: how write-zeroes reach the home image. 0: none since this daemon started serving; 1: their ranges are deallocated; 2: zeros are written, because the file system cannot deallocate (both only in a test build's I/O through the kernel's cache); 4: zeros are written by direct I/O. Any other value (3 was the log store's) is read as "not said" |
//! | 144 | 72 | the pump, before the store has a request: how many requests it submitted, their summed time from the queue's wait returning with the request to the store having it, the longest; the same after the store is done, from the request being finished to its commit, for reads and then for every other request |
//! | 216 | 48 | the store's I/O threads: how many (0 for a test build that does the I/O on the caller's thread); reads and writes on them now; requests waiting now for a thread, in their order, because one on the threads overlaps them or a flush is behind a write still there, and everything received after the first of them; the requests that waited so since the store began (only grows); the most reads and writes on the threads at once; the most requests waiting at once |
//! | 264 | 8 | `commands_aborted`: the queues' commands the driver ended with its abort (`-ENODEV`): the queue is being stopped. Each tag's last command ends so |
//! | 272 | 8 | `commands_failed`: the queues' commands that ended with any other result than OK: a commit or a fetch the driver refused, or one io_uring could not hand to it. Nothing is done about them but this count and the request log's line (see [`Queue::wait`](crate::pump::Queue::wait)) |
//! | 280 | 8 | `last_command_failure`: the result of the last of those, a negated error number, in the first 4 bytes as a signed number; 0 before the first |
//! | 288 | 8 | `cuts`: the cuts the store has counted since this daemon started serving (design §5.2). Not kept across a start (each daemon counts from 0), unless the store holds cuts and its start took their state up: then it counts on from the state's count |
//! | 296 | 8 | `cut_group`: the newest cut's transaction group; 0 before the first cut |
//! | 304 | 8 | `cut_opens`: whether the newest cut opens as itself (design §5.2): 1 if an import of the volume at its instant, with no rewind, opens its uberblock's pool state; 2 if it opens only with a rewind to its group; 0 before the first cut |
//! | 312 | 8 | `cut_state`: whether the store holds cuts, and what its start did with the state it found (`serve --hold-cuts`, M2.2b): 0 it holds none; 1 it took the state up; 2 it began a new one, which counts the whole volume as changed. Any other value is read as "not said" |
//! | 320 | 8 | `cuts_held`: the cuts held now (at most three: the one being uploaded, the one that waits, the one whose flush is under way) |
//! | 328 | 8 | `cut_copied_bytes`: the bytes the copies of held cuts take now |
//! | 336 | 8 | `cut_bound_bytes`: the bound on them |
//! | 344 | 8 | `cuts_abandoned`: the cuts abandoned at the bound or let go at a copy that could not be made, since the state began (kept across a start that takes the state up) |
//! | 352 | 8 | `intent_state`: what the start did with the intent map (M2.3): 0 the store keeps none (it holds no cuts); 1 it took the map up, so that only the regions it named count as changed where the cut state was begun anew; 2 it began a new map, which names every region. Any other value is read as "not said" |
//! | 360 | 8 | `intent_region_bytes`: the size of a region of the map |
//! | 368 | 8 | `intent_regions`: the volume's regions |
//! | 376 | 8 | `intent_named`: the regions the map names now |
//! | 384 | 8 | `intent_named_at_start`: the regions the map named when the start took it up (every region where it began one) |
//! | 392 | 24 | the map's syncs on the write path since this daemon started serving: how many, their summed time from the first page's write to the sync's end, the longest. A sync runs on the map's file's helper, not on the queue's thread, and covers every bit set since the one before it began |
//! | 416 | 8 | `intent_waits`: the writes and write-zeroes that waited for a sync of the map since this daemon started serving, those into a region whose bit was not durable. Only they and the requests behind them (one that overlaps them, a flush) waited |
//! | 424 | 8 | `upload_state`: what the uploader is doing (M2.4c). 0 off: this daemon does not upload; 1 no lease yet; 2 the lease is lost, for the rest of this instance; 3 idle: no cut to upload; 4 checking a cut against head's row; 5 reading one; 6 syncing the copies it was read from; 7 committing it; 8 waiting after an error or a commit given up; 9 stopped: the store kept a committed cut or, from M3.1c on, could not record a cut's base in the present map (the reason is given from M3.2 on); 10 (from the nineteenth version, M2.4f) waiting after a whole cut went before its commit: no whole cut can be uploaded now (under a load that fills the bound on copies before one is committed, say, or after its copies' sync failed), and the next whole cut is tried after the wait (one minute, doubling to fifteen; reset when a cut is committed). Any other value is read as "not said" |
//! | 432 | 8 | `upload_cut`: the cut under way, while checking, reading, syncing or committing; 0 otherwise |
//! | 440 | 8 | `upload_wait_ms`: while waiting (state 8 or 10), the wait as it began |
//! | 448 | 8 | `lease`: 0 none held; 1 held; 2 held, and the last renewal failed on object storage (the uploads go on under its epoch); 3 lost. Any other value is read as "not said" |
//! | 456 | 8 | `lease_epoch`: the epoch held, or, when lost, the epoch of the holder that has it (0 where not known) |
//! | 464 | 8 | `lease_expires_unix_ms`: while held, when the lease expires by the refs object's clock, in milliseconds since the Unix epoch |
//! | 472 | 96 | the uploader's figures since this daemon started serving: cuts uploaded, among them those of the whole volume, their blocks, cuts found committed already, cuts committed that had gone before their release, among them those the intent map names now, cuts committed that the store kept, mismatches, the cuts they abandoned, cuts lost before their commit, commits given up, steps that failed on object storage |
//! | 568 | 8 | `upload_checked`: what the last check found: 0 no check yet; 1 matched; a mismatch: 2 no row, 3 the row names another cut, 4 head's commit is not the row's, 5 the row cannot be read; 6 (from F1, with no new version: a reader of the nineteenth version from before it reads "not said") the row is of version 1, written by a daemon from before F1, and names the cut's base with head's group, but no commit: the first cut of part of the volume after an upgrade, or one after head moved within the row's group, which a row of version 1 cannot show. Any other value is read as "not said" |
//! | 576 | 8 | `upload_rule`: how the last cut uploaded went up: 0 none yet; 1 a delta onto the cut the row named; 2 the whole volume. Any other value is read as "not said" |
//! | 584 | 128 | `upload_why`: UTF-8, padded with zeros: why there is no lease, or the error, commit given up or whole cut lost the uploader waits after, or why its cut waits with no descent; and (from M3.2, with no new version: empty from a daemon before it) why it stopped: the cut the store kept, or the base it could not record |
//! | 712 | 128 | `lease_holder`: the holder the lease row names: this daemon's while held or unsure (as last held), another's when lost. A holder's name means one daemon (`--holder`, or the host's name and its machine id): a copy of a volume's files, a cloned VM image among them, must not be served under the same name |
//! | 840 | 128 | `upload_last_error`: the last step that failed on object storage |
//! | 968 | 8 | `cuts_replaced`: the cuts replaced by a newer cut before they were uploaded, since this daemon started serving (not kept across a start): the cut that waits when a newer cut's flush completes, and a cut whose flush is still under way at the next cut's instant; the newer cut takes the map either way. Over a window between two looks at one daemon whose flushes did not fail (a cut whose flush failed, which fails the volume, is in no count), the cuts the store counted balance: `cuts` = (`uploaded` + `upload_found_committed` − `upload_committed_gone` − `upload_committed_kept`) + `cuts_replaced` + `cuts_abandoned` + `cuts_held`, the first group being the cuts committed and let go. The counts come from the store and the uploader at slightly different times: compare them while the uploader is idle |
//! | 976 | 8 | `intent_header_sync`: whether the intent map's header is synced at each release of a committed cut and where a committed cut is named (M2.4d; on unless `serve --no-intent-header-sync` is given, since Q7): 1 on; any other value, off. A volume that holds no cuts keeps no intent map, and the field reads 0 there (N4 of the review of #133). Off, the header is written without a sync, and a power cut that loses it costs one whole upload. On, a sync of the map's file begins on its helper once the header is written. The release does not wait for it; a write into a clean region waits for it as for any sync of the map under way |
//! | 984 | 24 | the syncs of the map begun for a header with no write waiting, since this daemon started serving: how many, their summed time from begin to end, the longest. None where `intent_header_sync` is off. A header written while a sync for the writes that wait is under way is synced by the next, which is counted with the write path's (offset 392) when writes wait for it too |
//! | 1008 | 8 | `cut_holes`: the image's holes as the cut state holds them (M2.4e): 0 none (the store holds no cut, the state began from an intent map that named what changed, the image's file system could not say where its holes are, or the state is of an earlier version); 1 the set holds: the first cut held holds the whole volume, and a block of a hole chunk that nothing wrote since the state began reads as zeros in it, with no copy made at a write there; 2 the set was dropped, once that cut was uploaded or let go. Any other value is read as "not said" |
//! | 1016 | 8 | `cut_hole_chunks`: the chunks of 64 KiB the set named as holes when the cut state began. The count is kept once the set is dropped (`cut_holes` 2): it is what the state's first cut could read as zeros, not what it reads now. 0 where `cut_holes` is 0, no set having been taken. A volume whose image has no holes (made with `create --zero-fill`, or written through) has none, and its first cut copies every block written under it, as before M2.4e |
//! | 1024 | 8 | `upload_zero_blocks`: among the blocks of the cuts committed, those written as zeros with nothing read: blocks of a hole chunk that nothing wrote up to the cut's instant. Not in `upload_blocks` |
//! | 1032 | 8 | `upload_not_offered`: the cuts the check found committed while head's group was not theirs: head had moved past their commit, so no publish is made on them (M2.5-1) |
//! | 1040 | 56 | the publishes since this daemon started serving (M2.5-2): requests accepted (`publish_accepted`), snapshots published by this uploader (`publish_published`), requests found published already in object storage (`publish_found`), requests refused at once or once looked up (`publish_refused`), publishes dropped at their deadline (`publish_expired`), publishes withdrawn (`publish_withdrawn`), and the publishes pending at the uploader's last post (`publish_pending`) |
//! | 1096 | 8 | `publish_oldest_ms`: how long the oldest pending publish had pended at the uploader's last post; 0 where none pends |
//! | 1104 | 16 | the last snapshot published or found: its cut's number in its cut state (`publish_last_cut`) and its transaction group (`publish_last_group`); 0 and 0 before the first |
//! | 1120 | 128 | `publish_oldest`: UTF-8, padded with zeros: the name of the oldest pending publish; empty where none pends |
//! | 1248 | 128 | `publish_last`: the name of the last snapshot published or found; empty before the first |
//! | 1376 | 8 | `control`: the daemon's channel (`DIR/control` under the volume's run directory, M2.5-2): 0 none (a daemon that did not reach serving, or one whose file is of an earlier version); 1 it answers through the uploader; 2 it refuses every request `no-upload` (this daemon does not upload, another holds the lease, or the attachment record could not be read); 3 the socket could not be made, and the volume is served without it. Any other value is read as "not said" |
//! | 1384 | 24 | the channel's counts since this daemon started serving: requests answered, refusals included (`control_answered`); connections refused for their peer's user before they were read (`control_peer`); requests refused as `version` or `malformed` (`control_malformed`) |
//! | 1408 | 8 | `upload_cuts_lost_whole`: among the cuts lost before their commit (`upload_cuts_lost`), those that held the whole volume, since this daemon started serving (M2.4f). Each left the segments it PUT in object storage, in no commit |
//! | 1416 | 24 | the retires answered since this daemon started serving (M2.7b-2): `snap/<t>` retired (`publish_retired`), none there (`publish_retire_gone`), and naming another commit than the one asked, which is left (`publish_retire_other`). A retire that failed on object storage is in none: it counts as a step's error (`upload_errors`) |
//! | 1440 | 8 | `control_hung_up`: the channel's requests dropped since this daemon started serving, not handled and not answered, because their client had closed its connection by the time the request was read whole (a client that gave up while its request waited in the socket's queue). They are not in `control_answered`; each also makes a line on the daemon's standard error |
//! | 1448 | 8 | `stop_left`: the requests a stop left unanswered because its limit (`serve --stop-limit-s`) had passed while the store still held them (M3.1b): the daemon ended as after a kill, and the kernel issues them again to the next server. 0 unless the stop was forced; `status` prints `stop_forced` 1 where it is not 0, and 0 where it is |
//! | 1456 | 8 | `upload_bases_advanced`: the times a `cache` volume's base was advanced to a commit since this daemon started serving (M3.1c): after each of the uploader's commits, and at a check that found head to be the commit of the cut recorded as pending. 0 for a `complete` volume |
//! | 1464 | 8 | `upload_eviction`: whether a `cache` volume's eviction may go on, as the uploader's last check told the store (M3.1c): 0 not told (a `complete` volume, or no check yet), 1 allowed (head descends from the base), 2 stopped (it does not). Any other value is read as "not said" |
//! | 1472 | 8 | `cache_volume`: 1 where the volume is a `cache` volume (M3.8); 0 for a `complete` volume, whose daemon writes every field of the part as 0 but `cache_dirty_data_max`, `cache_floor`, the held writes' (`cache_hold` to `cache_held_oldest_ms`), `cache_fs_free` and `cache_reserve`, which both policies have (M3.8, step 3; 0 from a daemon before it), and, served with `--hydrate`, hydration's (M3.7): `cache_hydrate` 4 (`promoted`), `cache_hydrate_rate` (the rate given), `cache_hydrated` and `cache_hydrate_total` (the volume's blocks, both), with `cache_hydrate_hold`, `cache_hydrate_fetched` and `cache_hydrate_filled` 0. `status` prints every `cache_` line of a file of this version, and `cache_since_cut` (the intent map's regions named, `intent_named`, times `intent_region_bytes`: the regions written since the last cut, which no eviction may touch) only where this is 1. Any other value is read as 0 |
//! | 1480 | 8 | `cache_bound`: the bound the volume file records (version 3); 0 unbounded |
//! | 1488 | 8 | `cache_dirty_data_max`: `zfs_dirty_data_max` as `serve` read it last, at the start and on the free-space timer (once a second at most, as the queue turns, and once a second while writes are held); 0 where it cannot be read (the module not loaded). Both policies from M3.8's step 3 |
//! | 1496 | 8 | `cache_floor`: the floor *F*, 3 x that value rounded up to whole 4 MiB regions, or from the value the volume file recorded where none is readable; 0 on an unbounded volume while none is |
//! | 1504 | 8 | `cache_under_floor`: 1 where the bound is below the least bound with the floor now (the volume serves all the same, and the start said so on its standard error); 0 otherwise and unbounded. Any other value is read as 0 |
//! | 1512 | 24 | N3's count, by kind: `cache_used_image` (each chunk of the image with a slot of the present map its present bytes and at least 256 KiB, not the image's size on disk), `cache_used_copies` (`copies.img`'s length) and `cache_used_state` (`present.map`'s and `intent.map`'s lengths, and the small files' allowance of the least bound, a fixed 64 KiB, not their sizes). A daemon that holds no cuts (`serve --serve-without-upload`) counts the `copies.img` and `intent.map` it finds |
//! | 1536 | 8 | `cache_evictable`: bytes of candidates for eviction at the hand's last turn. 0 from a daemon before M3.8's eviction (step 4) |
//! | 1544 | 8 | `cache_overshoot`: used (the three counts) less the bound, where above 0; 0 unbounded |
//! | 1552 | 8 | `cache_overshoot_max`: the most overshoot since this daemon started serving: it stays at its peak when the overshoot falls |
//! | 1560 | 8 | `cache_past_bound`: the times the fallback was entered since this daemon started serving. 0 from a daemon before M3.8's step 4 |
//! | 1568 | 8 | `cache_hold`: the oldest held write's hold: 0 none, 1 the bound's, 2 free space, 3 ENOSPC. Any other value is read as "not said". 2 and 3 from M3.8's step 3, on both policies; 1 from step 4, on a bounded `cache` volume. 3 is latched (skyzfs/skyzfs#246): shown from the last ENOSPC for at least a second and until every write that met it is answered, whichever is later, so that a status written every 100 ms posts it though the timer's next turn holds the write again for free space; it may so be shown with no write held |
//! | 1576 | 24 | the held writes: held now (`cache_writes_held`), the most at once (`cache_writes_held_max`), the oldest's age in milliseconds (`cache_held_oldest_ms`), since it was first held. 0 before M3.8's step 3 |
//! | 1600 | 8 | `cache_fs_free`: the image's file system's free bytes (`f_bavail`) at the last `fstatfs` of the free-space timer, once a second while writes are held; 0 where it cannot be read, and before M3.8's step 3 |
//! | 1608 | 8 | `cache_reserve`: the reserve, the floor (`cache_floor`), on both policies: an allocating write is held while `cache_fs_free` is under it, but a write of the fallback; 0 where no value of `zfs_dirty_data_max` is known (a `complete` volume while ZFS is not loaded), and then ENOSPC alone holds |
//! | 1616 | 48 | the present map and the fetch since this daemon started serving: blocks present (`cache_present_blocks`), slots in use (`cache_slots_used`), fetches begun (`cache_fetches`), blocks filled (`cache_filled`), reads that waited for a fetch (`cache_reads_waited`) and reads waiting now (`cache_reads_waiting`) |
//! | 1664 | 8 | `cache_evicted`: the chunks evicted since this daemon started serving, a running total: each eviction's batch added as its marks are cleared (M3.8, step 4c). 0 for a `complete` volume and in a file of the twenty-fourth version |
//! | 1672 | 8 | `cache_passes`: the passes of eviction run since this daemon started serving, each counted once as it starts, however many steps it takes (M3.8, step 4c). 0 for a `complete` volume and in a file of the twenty-fourth version |
//! | 1680 | 8 | `cache_scrub`: 1 while a scrub is passed through, the agent having said `scrub running=yes` on the channel within the last 90 s and not `no` since (M3.8, step 6b; N3); 0 otherwise. Kept in memory, 0 at each start. 0 for a `complete` volume and in a file of the twenty-fifth version or before |
//! | 1688 | 8 | `cache_passed`: the blocks fetched while a scrub was passed through, and not stored, since this daemon started serving, a running total (M3.8, step 6b). 0 for a `complete` volume and in a file of the twenty-fifth version or before |
//! | 1696 | 8 | `cache_scrub_expired`: the times the pass-through ended because no `scrub running=yes` came for 90 s (the agent says it every 30 s while its scrub runs), since this daemon started serving, a running total (M3.8, step 6b, the lead's ruling). 0 for a `complete` volume and in a file of the twenty-fifth version or before |
//! | 1704 | 8 | `cache_hydrate`: where hydration stands (M3.7, `serve --hydrate`): 0 `idle` (not asked for), 1 `running` (also while every block is local, `cache_hydrated` at `cache_hydrate_total`, and the promotion waits for a held cut that counts the whole volume to be committed), 2 `held` (`cache_hydrate_hold` says by what), 3 `waiting` (object storage out of reach: a fetch of the walk's under way for 5 s or more, or one ended with an error and the walk not begun again), 4 `promoted` (every block local and the volume file says `complete`: promoted by this daemon, or a `complete` volume served with `--hydrate`), 5 `stopped` (the promotion failed: the volume is served on as `cache`). Any other value is read as "not said". 0 in a file of the twenty-sixth version or before |
//! | 1712 | 8 | `cache_hydrate_hold`: what holds the walk while `cache_hydrate` is 2, coded as `cache_hold`: 1 a write held by the bound, 2 a write held for free space or the file system's free bytes under the reserve and the walk's headroom, 3 ENOSPC (a held write's, or a fill of the walk's that met it); 0 otherwise |
//! | 1720 | 8 | `cache_hydrate_rate`: the walk's rate, bytes of blocks asked for a second; 0 unlimited, or not hydrating |
//! | 1728 | 8 | `cache_hydrated`: the volume's blocks local now (present in the map; every block once promoted); 0 not hydrating |
//! | 1736 | 8 | `cache_hydrate_total`: the volume's blocks; 0 not hydrating |
//! | 1744 | 8 | `cache_hydrate_fetched`: the blocks the walk asked object storage for since this daemon started serving, a running total |
//! | 1752 | 8 | `cache_hydrate_filled`: the blocks the walk's fetches filled since this daemon started serving, a running total (a block a write reached first is not filled) |
//! | 1760 | 8 | `cache_enospc_passed`: the blocks of fetches whose fill met a full file system (ENOSPC) and left them absent, passed through to the reads that waited for them and not stored, since this daemon started serving, a running total (M3.8, item 9; counted from M3.9's preparation). Not in `cache_passed`, a scrub's. 0 in a file of the twenty-seventh version or before |
//! | 1768 | 8 | `cache_enospc_reads`: the kernel's reads answered (a block at least) from such content, since this daemon started serving |
//! | 1776 | 8 | `cache_enospc_channel_reads`: the channel's reads (the agent's `read`) answered (a block at least) from such content, since this daemon started serving |
//! | 1784 | 8 | `cache_held_longest_ms`: the longest a write was held since this daemon started serving, in milliseconds, from when it was first held to its answer, or the oldest held write's age now where that is longer (G2's figure; `cache_held_oldest_ms` is the oldest's age now, 0 once nothing is held). Both policies, as the held writes' |
//! | 1792 | 8 | `cache_fetching_bytes`: the bytes of the fetches under way now (a read's miss and its read-ahead, a channel's read, hydration's walk); each becomes a fill of at most as many bytes when it ends |
//! | 1800 | 8 | `cache_fetching_bytes_max`: the most bytes of fetches under way at once since this daemon started serving |
//! | 1808 | 8 | `held_max`: the most requests fetched and not committed at once since this daemon started serving (`held` is the count now): at most the depth (offset 14), and at the depth every tag was taken at some instant. 0 in a file of the twenty-seventh version or before, which has no such line |
//! | 1816 | 40 | the bytes offered to object storage since this daemon started serving, by the key's kind: `put_bytes_segment`, `put_bytes_node`, `put_bytes_commit`, `put_bytes_refs` (the refs object, rewritten at each commit and each lease write) and `put_bytes_other` (everything else: superblock, manifests, snapshots). Every `put` and conditional `put` of every caller (the cuts, the lease, the publishes) and every attempt the uploader made, a failed one included, its body's length at the call (M4.1). From the twenty-ninth version on; the fields from here to 2016 are 0 on a volume that does not upload |
//! | 1856 | 40 | the committed cuts' bytes by kind, without repeats: `committed_bytes_segment`, `_node`, `_commit`, `_refs`, `_other`. For each key a committed attempt PUT, its last copy. Charged when the step that ends the attempt is taken (`Uploaded`, `UploadedNotHeld`, `Kept`, a cut found committed, and a stop after the commit landed) |
//! | 1896 | 8 | `lost_resent_bytes`: the earlier copies of a key PUT again within one attempt of a cut (the uploader's re-step), and the conditional PUTs of a cut that lost their race, whatever the attempt's end |
//! | 1904 | 8 | `lost_cut_bytes`: the last copies of the attempts that ended before their commit: a cut lost (`upload_cuts_lost`), a commit given up (`upload_given_up`), and a stop before the swap (which no count of the uploader's says) |
//! | 1912 | 8 | `abandoned_bytes`: the last copies of the attempts a mismatch ended. No attempt PUTs before its check, so this is 0: a value above 0 is a defect of the counting or of the driver's order, not a measurement |
//! | 1920 | 8 | `not_a_cut_lease_bytes`: the lease's PUTs (take, renewals, release); not part of a cut |
//! | 1928 | 8 | `not_a_cut_publish_bytes`: the publishes' and retires' PUTs; not part of a cut |
//! | 1936 | 8 | `upload_discard_saved_blocks`: among the blocks of the cuts committed, those discarded after a write in the cut's epochs (M4.2): written as zeros, a hole, with their read saved, and the PUT of their content where it was not all zeros. Not in `upload_blocks` nor `upload_zero_blocks`. From the thirtieth version on; reserved and written 0 in the twenty-ninth (it was to hold the bytes of the held cuts a mismatch abandons, dropped before any release wrote it, M4.1, the plan's §7) |
//! | 1944 | 8 | `put_bytes_sdk_extra_cut`: the bodies the AWS SDK sent again below the store for a cut's PUT (attempts after the first of one call), charged when the cut's attempt ends, with its own bytes: a cut still under way shows none here. Not in `put_bytes_*` |
//! | 1952 | 8 | `put_bytes_sdk_extra_not_a_cut`: the same for the lease's and the publishes' PUTs |
//! | 1960 | 8 | `put_sdk_interceptor`: how the SDK's resends are counted: 0 not counted (the two fields above stay 0, and the SDK may have sent up to three times what the store was handed); 1 counted and told apart by caller; 2 counted and not told apart (every resend in `put_bytes_sdk_extra_cut`, an upper bound). Any other value is read as "not said" |
//! | 1968 | 8 | `last_cut`: the last cut this daemon's uploader committed, its number in its cut state; 0 before the first. Sampled: a cut committed and followed by another between two writes of the file is never seen here |
//! | 1976 | 40 | that cut's committed bytes by kind: `last_cut_bytes_segment`, `_node`, `_commit`, `_refs`, `_other`. Sampled, as `last_cut` |
//! | 2016 | 8 | `upload_discard_holes`: among the blocks of the cuts committed, those discarded and not written in the cut's epochs (M4.2): a hole over content committed before, for which no read or PUT was due. Not in `upload_blocks` nor `upload_zero_blocks`. From the thirtieth version on, as the three after it |
//! | 2024 | 8 | `discard_ops`: the discards the store applied since this daemon started serving (ranges, a `cache` volume's included) |
//! | 2032 | 8 | `discard_blocks`: the blocks those discards noted as discarded in the open map (whole blocks; a block noted again counted again; before a later write clears it). 0 on a `cache` volume, which notes none (M4.2). The bits are in memory only: a restart forgets them |
//! | 2040 | 8 | `discard_start_whole`: the times this daemon's start found the newest cut it took up following a rewind of the pool (its group below the rings' top, or the top's group in another state) and made the next cut whole, as a rewind seen while serving does; 0 or 1. It counts also a start after a clean stop with export where a group since the newest cut was synced with no flush the daemon saw (an export under `zfs_nocacheflush=1`), and after a kill or a take-over between an applied uberblock and its flush: those cannot be told from a start after `-F`, and the held cut under upload is abandoned. A rewind seen while serving is not counted here |
//! | 2048 | 8 | `sweep_sweeping`: 1 where this daemon's uploader sweeps the volume's objects (M4.4), 0 where it does not (every key below then 0) |
//! | 2056 | 8 | `sweeps`: the sweeps begun since this daemon started serving |
//! | 2064 | 8 | `sweeps_done`: among them, those that ended with every DELETE made |
//! | 2072 | 8 | `sweeps_given_up`: those given up: at the stop's limit, a DELETE that timed out or failed, the lease's margin, or a mark that could not be finished |
//! | 2080 | 8 | `sweeps_refused`: those refused before any DELETE: a row this build cannot read, a pin nothing explains, rows not read as one version |
//! | 2088 | 8 | `sweeps_failed`: those that failed to begin: the engine held writes, or object storage could not be reached |
//! | 2096 | 8 | `sweeps_given_up_in_a_row`: the sweeps given up in a row, now; three reopen Q4 of the design note |
//! | 2104 | 8 | `sweep_deleted`: the keys deleted by every sweep |
//! | 2112 | 8 | `sweep_deleted_bytes`: their bytes, as the listing gave them (0 for a key listed with no size) |
//! | 2120 | 8 | `sweep_longest_ms`: the longest a sweep held the uploads, in milliseconds |
//! | 2128 | 8 | `sweep_retired_since`: the retires that landed since the last sweep began |
//! | 2136 | 8 | `sweep_asked`: 1 where a sweep is asked through the channel and has not run yet |
//! | 2144 | 8 | `sweep_last_began_unix_ms`: when the last sweep began, Unix milliseconds of this node's wall clock; 0 before the first |
//! | 2152 | 8 | `sweep_last_why`: why the last sweep was due: 0 `none`, 1 `forced`, 2 `asked`, 3 `first` (ten minutes after the lease was first held), 4 `growth`, 5 `retire` (a day after a retire) |
//! | 2160 | 8 | `sweep_last_ended`: how the last sweep ended: 0 `none`, 1 `done`, 2 `refused`, 3 `given-up`, 4 `failed` |
//! | 2168 | 8 | `sweep_last_reference_ms`: the last sweep's reference: the `refs` object's time on the store's clock, Unix milliseconds; what is PUT after it is not judged by it |
//! | 2176 | 8 | `sweep_last_mark_ms`: the last sweep's mark, in milliseconds |
//! | 2184 | 8 | `sweep_last_took_ms`: the whole last sweep, in milliseconds |
//! | 2192 | 8 | `sweep_last_roots`: the root commits it walked, young ones and parents included |
//! | 2200 | 8 | `sweep_last_young`: among them, the young commits |
//! | 2208 | 8 | `sweep_last_gets`: the GETs its mark made |
//! | 2216 | 8 | `sweep_last_deleted_manifest`: the keys of the phase `manifest` the last sweep deleted |
//! | 2224 | 8 | `sweep_last_deleted_commit`: the keys of the phase `commit` the last sweep deleted |
//! | 2232 | 8 | `sweep_last_deleted_node`: the keys of the phase `node` the last sweep deleted |
//! | 2240 | 8 | `sweep_last_deleted_seg`: the keys of the phase `seg` the last sweep deleted |
//! | 2248 | 8 | `sweep_last_deleted_bytes_manifest`: their bytes |
//! | 2256 | 8 | `sweep_last_deleted_bytes_commit`: their bytes |
//! | 2264 | 8 | `sweep_last_deleted_bytes_node`: their bytes |
//! | 2272 | 8 | `sweep_last_deleted_bytes_seg`: their bytes |
//! | 2280 | 8 | `sweep_last_given_up`: the DELETEs of the last sweep given up or failed |
//! | 2288 | 8 | `sweep_last_live_slice_bytes`: the bytes of the live segments' slices the roots reach (Σ Lₛ, the design note's §6) |
//! | 2296 | 8 | `sweep_last_dead_slice_bytes`: the dead slices' bytes in the live segments (D = Σ (Tₛ − Lₛ)) |
//! | 2304 | 8 | `sweep_last_segment_bytes`: the segments' bytes left after the last sweep, as listed (Σ Tₛ) |
//! | 2312 | 8 | `sweep_last_unsized_segments`: the live segments listed with no size, not in D |
//! | 2320 | 8 | `sweep_last_stray`: the stray pins the last sweep reported (Q7) |
//! | 2328 | 8 | `encryption`: 1 where the volume is encrypted (suite 1), 0 plain (M4.5f): every key below is 0 on a plain volume |
//! | 2336 | 8 | `key_id`: the volume key's id in its lineage; 0 plain |
//! | 2344 | 8 | `put_bytes_crypto`: the bytes encryption added within the bytes PUT (`put_bytes_*`): frames' tags, sealed objects' salt, tag and envelope, by the meter's function (M4.5e6), every view |
//! | 2352 | 8 | `auth_failures_frame`: the steps of the uploader that failed on a segment's frame that did not authenticate |
//! | 2360 | 8 | `auth_failures_object`: those that failed on a sealed object that did not authenticate (the refs object, a manifest, a clone base), or a plain one where a sealed one was expected. Every refs object refused at its opening (`RefError::Format`) is counted here, at a cut, a start's check and a sweep's check alike, so a refs object truncated or garbled by a store fault counts too |
//! | 2368 | 8 | `auth_failures_superblock`: the superblocks that failed their MAC: at step 8 of the start, and at an open of the uploader's engine |
//! | 2376 | 8 | `auth_failures_hash`: the steps that failed on a commit or a node whose bytes are not of its hash |
//! | 2384 | 8 | `refs_seq_high`: the highest refs `seq` accepted this serve (step f4) |
//! | 2392 | 8 | `refs_seq_mark`: the `seq` in `refs.mark` on disk; 0 where there is none (step f4) |
//! | 2400 | 8 | `refs_replay_refusals_seq`: refs versions refused by the mark's rule 1, `seq` below the mark (step f4) |
//! | 2408 | 8 | `refs_replay_refusals_body`: by rule 2, the mark's `seq` with another body (step f4) |
//! | 2416 | 8 | `refs_replay_refusals_head`: by rule 3, a head that does not descend from the mark's (step f4) |
//! | 2424 | 8 | `refs_replay_refusals_rows`: by rule 4, snapshot rows not the mark's (step f4) |
//! | 2432 | 8 | `refs_refused`: 1 while a refusal is recorded in `refs.mark`: nothing is uploaded until `accept-refs` (step f4) |
//! | 2440 | 8 | `sb_generation`: `sb.copy`'s generation: at the start, and as step 8 takes a verified successor |
//! | 2448 | 8 | `sb_refused`: 1 where step 8 of the start stopped the uploads: `sb/0` neither `sb.copy` nor a verified successor of a higher generation; the pool is still served |
//! | 2456 | 8 | `kdf_unlocked`: 1 where this start ran its KDF without the node's lock (its directory could not be made) |
//! | 2464 | 8 | `segment_id_reused`: the times a segment's id was found taken by other bytes (`SegmentIdReused`): each redoes the cut under new ids; a second in a row on one cut stops the uploads |
//! | 2472 | 8 | `refs_walk_missing`: the start's walks from head to the mark that met a commit not found: no verdict, the uploads wait (step f4) |
//! | 2480 | 8 | `accept_refs_refused`: `accept-refs` answers on the channel refused for a wrong MAC (step f4) |
//! | 2488 | 8 | `cut_back_older`: the states whose first uberblock counted as following an import that went back because the import read the root block of an older state (design §5.2, R1): the cuts held were abandoned, the next cut is whole, and publishes asked before are refused `rewound` |
//! | 2496 | 8 | `cut_back_other`: those where it read a block that is the root of no state the rings held (R2) |
//! | 2504 | 8 | `cut_back_unseen`: those with nothing to judge by, a device made with no import seen or taken over with no note (R3) |
//! | 2512 | 8 | `cut_back_checkpoint`: those whose uberblock is of a rewind to a pool checkpoint (R4). A state can count under more than one of the four |
//!
//! All times are nanoseconds of the monotonic clock, since this daemon
//! started serving. Sums and counts only grow, so a reader takes the
//! difference of two looks for a window (the bytes too, but `last_cut`
//! and `last_cut_bytes_*`, which are sampled); a longest time is of the whole
//! time served and has no difference. What each number means exactly
//! is at [`PumpTiming`].
//!
//! # The rules
//!
//! - **It is off the path of requests, in both directions.** The queue
//!   thread only puts its counters on a [`Board`], which takes a lock
//!   for a copy and does no I/O. A thread of its own
//!   ([`Board::publish`]) writes the file. A write that fails holds no
//!   request and fails none: it is counted, and tried again no sooner
//!   than the next interval.
//! - **It converges.** After the last change, the file shows it within
//!   one interval plus the time of one write, with no further request
//!   arriving: the publishing thread is woken by the change itself and
//!   sleeps only until the interval since its last write is over. With
//!   the interval `serve` uses (100 ms) the stated bound is 200 ms.
//! - **Nothing is rewritten while nothing changes**, and the publishing
//!   thread does not wake while nothing changes: it waits for a change
//!   without a time limit.
//! - **At most one write per interval**, however fast the counters
//!   move, **except a write asked for again** ([`Board::write_again`]),
//!   which is made at once.
//! - When the daemon stops in order, the last counters are written
//!   before [`Board::publish`] returns, whatever the interval.
//!
//! # The time
//!
//! "Milliseconds since boot" is the first field of `/proc/uptime`,
//! which counts time in suspend and has a hundredth of a second.
//! (The crate has no `unsafe`, so it does not call `clock_gettime`.)
//! `status` prints the age of the counters from it.
//!
//! # The metrics
//!
//! `serve --metrics-listen` or `--metrics-socket` (M4.1 part B) answers
//! `GET /metrics` with [`exposition`] of the last status the publishing
//! thread handed over ([`Board::latest`], kept under a lock of its own
//! that the queue threads never take), so the endpoint shows nothing the
//! status file does not. [`KINDS`] says of every key whether it is a
//! counter, a gauge, an enumeration or a text; a key it does not name
//! fails a test, and is not exposed. The counters are those of one
//! start: they begin at zero at each start, and what moved between the
//! last scrape and a `kill -9` is not recorded anywhere.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::lifecycle::{DeviceState, Held, Located, Whose};
use crate::pump::{Counters, PumpTiming};
use crate::records::StoredFailure;
use skyzfs_local::inplace::{Cut, Cuts, IoQueue};
use skyzfs_local::store::Spent;

/// The file's name under the volume's run directory.
pub const STATUS: &str = "status";

const MAGIC: &[u8; 8] = b"SKYZST33";
/// The version this crate writes.
pub const VERSION: u32 = 33;
const LEN: usize = 2520;

/// Where the counts of imports that went back begin (version 33): four of
/// 8 bytes, in the order of [`ImportsShown::fields`].
const IMPORTS_AT: usize = 2488;
/// The thirty-second version, still read: up to the encryption, at the
/// same places.
const THIRTY_SECOND_MAGIC: &[u8; 8] = b"SKYZST32";
const THIRTY_SECOND_LEN: usize = 2488;

/// Where the encryption's fields begin (version 32): [`ENCRYPTION_FIELDS`]
/// of 8 bytes, in the order of [`ENCRYPTION_KEYS`].
const ENCRYPTION_AT: usize = 2328;
/// The encryption's fields (M4.5f, `docs/skyzfs-m4-encryption-daemon-plan.md`
/// §1.12).
pub const ENCRYPTION_FIELDS: usize = 20;
/// The thirty-first version, still read: up to the sweeps, at the same
/// places.
const THIRTY_FIRST_MAGIC: &[u8; 8] = b"SKYZST31";
const THIRTY_FIRST_LEN: usize = 2328;

/// The encryption's keys, in the file's order (version 32; the plan's
/// §1.12 table, its order).
pub const ENCRYPTION_KEYS: [&str; ENCRYPTION_FIELDS] = [
    "encryption",
    "key_id",
    "put_bytes_crypto",
    "auth_failures_frame",
    "auth_failures_object",
    "auth_failures_superblock",
    "auth_failures_hash",
    "refs_seq_high",
    "refs_seq_mark",
    "refs_replay_refusals_seq",
    "refs_replay_refusals_body",
    "refs_replay_refusals_head",
    "refs_replay_refusals_rows",
    "refs_refused",
    "sb_generation",
    "sb_refused",
    "kdf_unlocked",
    "segment_id_reused",
    "refs_walk_missing",
    "accept_refs_refused",
];

/// Where the sweeps' fields begin (version 31): [`SWEEP_FIELDS`] of 8
/// bytes, in the order of [`SWEEP_KEYS`].
const SWEEPS_AT: usize = 2048;
/// The sweeps' fields.
pub const SWEEP_FIELDS: usize = 35;
/// The thirtieth version, still read: up to the discards, at the same
/// places.
const THIRTIETH_MAGIC: &[u8; 8] = b"SKYZST30";
const THIRTIETH_LEN: usize = 2048;

/// The sweeps' keys, in the file's order (version 31).
pub const SWEEP_KEYS: [&str; SWEEP_FIELDS] = [
    "sweep_sweeping",
    "sweeps",
    "sweeps_done",
    "sweeps_given_up",
    "sweeps_refused",
    "sweeps_failed",
    "sweeps_given_up_in_a_row",
    "sweep_deleted",
    "sweep_deleted_bytes",
    "sweep_longest_ms",
    "sweep_retired_since",
    "sweep_asked",
    "sweep_last_began_unix_ms",
    "sweep_last_why",
    "sweep_last_ended",
    "sweep_last_reference_ms",
    "sweep_last_mark_ms",
    "sweep_last_took_ms",
    "sweep_last_roots",
    "sweep_last_young",
    "sweep_last_gets",
    "sweep_last_deleted_manifest",
    "sweep_last_deleted_commit",
    "sweep_last_deleted_node",
    "sweep_last_deleted_seg",
    "sweep_last_deleted_bytes_manifest",
    "sweep_last_deleted_bytes_commit",
    "sweep_last_deleted_bytes_node",
    "sweep_last_deleted_bytes_seg",
    "sweep_last_given_up",
    "sweep_last_live_slice_bytes",
    "sweep_last_dead_slice_bytes",
    "sweep_last_segment_bytes",
    "sweep_last_unsized_segments",
    "sweep_last_stray",
];

/// The uploader's blocks of discards whose read was saved (version 30),
/// in the twenty-ninth version's reserved slot.
const DISCARD_SAVED_AT: usize = 1936;
/// Where the four counters of discards the thirtieth version appends
/// begin: `upload_discard_holes`, `discard_ops`, `discard_blocks`,
/// `discard_start_whole`.
const DISCARDS_AT: usize = 2016;

/// The twenty-ninth version, still read: up to the bytes PUT, at the
/// same places, with the slot at 1936 reserved.
const TWENTY_NINTH_MAGIC: &[u8; 8] = b"SKYZST29";
const TWENTY_NINTH_LEN: usize = 2016;

/// Where the bytes PUT begin (version 29): after `held_max`,
/// [`PUT_BYTES_FIELDS`] fields of 8 bytes, in the order of
/// [`put_bytes_fields`].
const PUT_BYTES_AT: usize = 1816;
/// The slots of the bytes PUT, the reserved one included.
const PUT_BYTES_FIELDS: usize = 25;
/// The slot among them that the twenty-ninth version reserved (offset
/// 1936): not one of the bytes PUT. The thirtieth puts
/// `upload_discard_saved_blocks` there ([`DISCARD_SAVED_AT`]).
const PUT_BYTES_RESERVED: usize = 15;
/// The fields of the bytes PUT that are read, printed and exposed: every
/// slot but the reserved one.
const PUT_BYTES_SHOWN: usize = PUT_BYTES_FIELDS - 1;

/// The twenty-eighth version, still read: up to `held_max`, at the same
/// places, without the bytes PUT.
const TWENTY_EIGHTH_MAGIC: &[u8; 8] = b"SKYZST28";
const TWENTY_EIGHTH_LEN: usize = 1816;

/// Where the most requests in flight at once lies (from version 28):
/// after the `cache` part.
const HELD_MAX_AT: usize = 1808;

/// The twenty-seventh version, still read: up to hydration's last, at
/// the same places; its `cache` part has
/// [`TWENTY_SEVENTH_CACHE_FIELDS`] fields, and the twenty-eighth's are
/// read as 0.
const TWENTY_SEVENTH_MAGIC: &[u8; 8] = b"SKYZST27";
const TWENTY_SEVENTH_LEN: usize = 1760;
/// The fields of the twenty-seventh version's `cache` part.
const TWENTY_SEVENTH_CACHE_FIELDS: usize = 36;

/// The twenty-sixth version, still read: up to hydration, at the same
/// places; its `cache` part has [`TWENTY_SIXTH_CACHE_FIELDS`] fields,
/// and hydration's are read as 0.
const TWENTY_SIXTH_MAGIC: &[u8; 8] = b"SKYZST26";
const TWENTY_SIXTH_LEN: usize = 1704;
/// The fields of the twenty-sixth version's `cache` part.
const TWENTY_SIXTH_CACHE_FIELDS: usize = 29;

/// The twenty-fifth version, still read: up to the scrub passed
/// through, at the same places; its `cache` part has
/// [`TWENTY_FIFTH_CACHE_FIELDS`] fields, and the scrub and the blocks
/// passed through and the expiries are read as 0.
const TWENTY_FIFTH_MAGIC: &[u8; 8] = b"SKYZST25";
const TWENTY_FIFTH_LEN: usize = 1680;
/// The fields of the twenty-fifth version's `cache` part.
const TWENTY_FIFTH_CACHE_FIELDS: usize = 26;

/// The twenty-fourth version, still read: up to the chunks evicted, at
/// the same places; its `cache` part has [`TWENTY_FOURTH_CACHE_FIELDS`]
/// fields, and the chunks evicted and the passes are read as 0.
const TWENTY_FOURTH_MAGIC: &[u8; 8] = b"SKYZST24";
const TWENTY_FOURTH_LEN: usize = 1664;
/// The fields of the twenty-fourth version's `cache` part.
const TWENTY_FOURTH_CACHE_FIELDS: usize = 24;

/// The twenty-third version, still read: up to the eviction, at the
/// same places.
const TWENTY_THIRD_MAGIC: &[u8; 8] = b"SKYZST23";
const TWENTY_THIRD_LEN: usize = 1472;

/// Where a `cache` volume's part begins (M3.8): [`CACHE_FIELDS`] fields
/// of 8 bytes, in the order of [`cache_fields`].
const CACHE_AT: usize = 1472;
/// The fields of a `cache` volume's part.
const CACHE_FIELDS: usize = 42;

/// The twenty-second version, still read: up to the stop's requests
/// left, at the same places.
const TWENTY_SECOND_MAGIC: &[u8; 8] = b"SKYZST22";
const TWENTY_SECOND_LEN: usize = 1456;

/// The twenty-first version, still read: up to the stop's requests
/// left, at the same places.
const TWENTY_FIRST_MAGIC: &[u8; 8] = b"SKYZST21";
const TWENTY_FIRST_LEN: usize = 1448;

/// The twentieth version, still read: up to the requests dropped for a
/// client that hung up, at the same places.
const TWENTIETH_MAGIC: &[u8; 8] = b"SKYZST20";
const TWENTIETH_LEN: usize = 1440;

/// The nineteenth version, still read: up to the retires, at the same
/// places.
const NINETEENTH_MAGIC: &[u8; 8] = b"SKYZST19";
const NINETEENTH_LEN: usize = 1416;

/// The eighteenth version, still read: up to the whole cuts lost, at
/// the same places.
const EIGHTEENTH_MAGIC: &[u8; 8] = b"SKYZST18";
const EIGHTEENTH_LEN: usize = 1408;

/// The seventeenth version, still read: up to the publishes, at the
/// same places.
const SEVENTEENTH_MAGIC: &[u8; 8] = b"SKYZST17";
const SEVENTEENTH_LEN: usize = 1032;

/// The sixteenth version, still read: up to the image's holes, at the
/// same places.
const SIXTEENTH_MAGIC: &[u8; 8] = b"SKYZST16";
const SIXTEENTH_LEN: usize = 1008;

/// The fifteenth version, still read: up to the header's sync, at the
/// same places.
const FIFTEENTH_MAGIC: &[u8; 8] = b"SKYZST15";
const FIFTEENTH_LEN: usize = 976;

/// The fourteenth version, still read: up to the uploader, at the same
/// places.
const FOURTEENTH_MAGIC: &[u8; 8] = b"SKYZST14";
const FOURTEENTH_LEN: usize = 424;

/// The thirteenth version: the fourteenth without its intent map
/// (offset 352), which is read as absent.
const THIRTEENTH_MAGIC: &[u8; 8] = b"SKYZST13";
const THIRTEENTH_LEN: usize = 352;

/// The twelfth version: the thirteenth without its held cuts (offset
/// 312), which are read as absent.
const TWELFTH_MAGIC: &[u8; 8] = b"SKYZST12";
const TWELFTH_LEN: usize = 312;

/// The eleventh version: the twelfth without whether the newest cut
/// opens as itself, and with four fields of the pump's time to the
/// taking after its other times (offset 216, 32 bytes), so that the
/// fields after them lie [`ELEVENTH_SHIFT`] bytes later.
const ELEVENTH_MAGIC: &[u8; 8] = b"SKYZST11";
const ELEVENTH_LEN: usize = 336;
/// How much later than here the eleventh version's fields after the
/// pump's times lie.
const ELEVENTH_SHIFT: usize = 32;

/// The tenth version, the last with the log store's fields. A file of
/// it is still read, without them and without cuts.
const TENTH_MAGIC: &[u8; 8] = b"SKYZST10";
const TENTH_LEN: usize = 2032;
/// The ninth version: the tenth without the commands the driver ended
/// otherwise than OK (offset 2008), which are read as zero.
const NINTH_MAGIC: &[u8; 8] = b"SKYZSTA9";
const NINTH_LEN: usize = 2008;
/// The eighth version: the ninth without the I/O threads' queue (offset
/// 1960), which is read as absent.
const EIGHTH_MAGIC: &[u8; 8] = b"SKYZSTA8";
const EIGHTH_LEN: usize = 1960;

/// What the file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// The version of the file it was read from: 8 to [`VERSION`]. A
    /// file is always written as [`VERSION`], whatever this says.
    /// `status` prints it (`status_version`), so that whoever reads
    /// it can tell a field an older file did not have from a zero the
    /// daemon counted.
    pub version: u32,
    /// The daemon's process id.
    pub pid: u32,
    /// Queues.
    pub queues: u16,
    /// Depth of each queue.
    pub depth: u16,
    /// The boot it was written in.
    pub boot: [u8; 16],
    /// The store's identity.
    pub identity: [u8; 16],
    /// When it was written, in milliseconds since boot.
    pub written_ms: u64,
    /// The pump's counters.
    pub counters: Counters,
    /// Writes of the file that failed.
    pub failures: u64,
    /// First writes of a tag that were copied once more, from the
    /// transport's own buffer, since this daemon started serving.
    pub first_write_copies: u64,
    /// How long the start took until the device served, in
    /// milliseconds.
    pub start_ms: u64,
    /// The store and the pump as the queue thread posts them.
    pub shown: StoreShown,
}

/// The count of cuts and the newest cut, as the status file carries
/// them: the store's [`Cuts`] without its rewind mark, which the file
/// does not carry (the uploader reads the mark from the store, M2.6a). A
/// type of the status's own, so that no reader takes a mark the file
/// never held for "no rewind" (N4 of the review of #140).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CutsShown {
    /// The cuts counted, in the cut state's numbering.
    pub count: u64,
    /// The newest cut; `None` before the first.
    pub newest: Option<Cut>,
}

impl From<Cuts> for CutsShown {
    fn from(cuts: Cuts) -> Self {
        Self {
            count: cuts.count,
            newest: cuts.newest,
        }
    }
}

/// The store and the pump as the queue thread posts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StoreShown {
    /// How write-zeroes reach the home image.
    pub zeroes: ZeroesShown,
    /// Where the pump's time went.
    pub pump: PumpTiming,
    /// The store's I/O threads' queue. `None` in a file of the eighth
    /// version.
    pub io_queue: Option<IoQueue>,
    /// The count of cuts and the newest cut. `None` in a file of a
    /// version before the eleventh.
    pub cuts: Option<CutsShown>,
    /// The held cuts. `None` in a file of a version before the
    /// thirteenth.
    pub held: Option<HeldShown>,
    /// The intent map. `None` in a file of a version before the
    /// fourteenth.
    pub intent: Option<IntentShown>,
    /// The uploader. `None` in a file of a version before the
    /// fifteenth. Posted by the uploader's thread
    /// ([`Board::post_upload`]), not with the rest.
    pub upload: Option<UploadShown>,
    /// The daemon's channel. `None` in a file of a version before the
    /// eighteenth. Posted by the channel's thread and by serve
    /// ([`Board::post_channel`]), not with the rest.
    pub channel: Option<ChannelShown>,
    /// A `cache` volume's count and bound (M3.8). `None` in a file of a
    /// version before the twenty-fourth.
    pub cache: Option<CacheShown>,
    /// The store's discards (M4.2). `None` in a file of a version before
    /// the thirtieth.
    pub discards: Option<DiscardsShown>,
    /// The volume's encryption (M4.5f). `None` in a file of a version
    /// before the thirty-second. Posted by serve and the uploader's
    /// thread ([`Board::post_encryption`]), not with the rest.
    pub encryption: Option<EncryptionShown>,
    /// The imports that went back (design §5.2). `None` in a file of a
    /// version before the thirty-third.
    pub imports: Option<ImportsShown>,
}

/// The volume's encryption, its key and the uploader's checks with it
/// (M4.5f, version 32): the fields of [`ENCRYPTION_KEYS`], in their
/// order. Every one is 0 on a plain volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EncryptionShown {
    /// The fields, in the order of [`ENCRYPTION_KEYS`].
    pub fields: [u64; ENCRYPTION_FIELDS],
}

impl EncryptionShown {
    /// The field `key` of [`ENCRYPTION_KEYS`]; 0 for a key that is not
    /// one.
    pub fn get(&self, key: &str) -> u64 {
        ENCRYPTION_KEYS
            .iter()
            .position(|k| *k == key)
            .map_or(0, |i| self.fields[i])
    }

    /// Set the field `key` of [`ENCRYPTION_KEYS`]; a key that is not one
    /// sets nothing.
    pub fn set(&mut self, key: &str, value: u64) {
        if let Some(i) = ENCRYPTION_KEYS.iter().position(|k| *k == key) {
            self.fields[i] = value;
        }
    }
}

/// The store's discards since this daemon started serving (M4.2,
/// version 30).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiscardsShown {
    /// The discards applied (ranges).
    pub ops: u64,
    /// The blocks they noted as discarded; 0 on a `cache` volume.
    pub blocks: u64,
    /// The whole cuts the start's rewind check marked: 0 or 1.
    pub start_whole: u64,
}

/// The states whose first uberblock counted as following an import that
/// went back, since this daemon started serving, by why (design §5.2,
/// version 33). A state can count under more than one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImportsShown {
    /// The import read an older state's root block (R1).
    pub older: u64,
    /// It read a block that is no known state's root (R2).
    pub other: u64,
    /// There was nothing to judge by (R3).
    pub unseen: u64,
    /// The uberblock is of a rewind to a checkpoint (R4).
    pub checkpoint: u64,
}

impl ImportsShown {
    /// The four, with their keys, in the file's order.
    fn fields(&self) -> [(&'static str, u64); 4] {
        [
            ("cut_back_older", self.older),
            ("cut_back_other", self.other),
            ("cut_back_unseen", self.unseen),
            ("cut_back_checkpoint", self.checkpoint),
        ]
    }
}

/// The longest of the status file's texts, in bytes.
pub const TEXT: usize = 128;

/// A short text in the status file: UTF-8, padded with zeros.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Text([u8; TEXT]);

impl Default for Text {
    fn default() -> Self {
        Self([0; TEXT])
    }
}

impl Text {
    /// `text`, cut at a character's boundary to [`TEXT`] bytes, with each
    /// control character (a line's end among them) made a space: `status`
    /// prints one line per key.
    pub fn new(text: &str) -> Self {
        let mut bytes = [0; TEXT];
        let mut at = 0;
        for c in text.chars() {
            let c = if c.is_control() { ' ' } else { c };
            let len = c.len_utf8();
            if at + len > TEXT {
                break;
            }
            c.encode_utf8(&mut bytes[at..at + len]);
            at += len;
        }
        Self(bytes)
    }

    /// The text, up to its first zero; a byte that is not UTF-8 is read
    /// as the replacement character.
    pub fn said(&self) -> String {
        let end = self.0.iter().position(|b| *b == 0).unwrap_or(TEXT);
        String::from_utf8_lossy(&self.0[..end]).into_owned()
    }

    fn of(bytes: &[u8]) -> Self {
        let mut text = [0; TEXT];
        text.copy_from_slice(&bytes[..TEXT]);
        Self(text)
    }
}

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.said())
    }
}

/// An enum the status file holds as a code: what each value is and what
/// `status` prints of it, and a value of the file this version does not
/// know (`Unsaid`).
macro_rules! coded {
    (
        $(#[$meta:meta])*
        $name:ident {
            $($(#[$vmeta:meta])* $variant:ident = $code:literal, $word:literal;)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
        pub enum $name {
            $($(#[$vmeta])* $variant,)*
            /// The file holds a value this version does not know.
            Unsaid,
        }

        impl $name {
            fn code(self) -> u64 {
                match self {
                    $(Self::$variant => $code,)*
                    Self::Unsaid => u64::MAX,
                }
            }

            fn of(code: u64) -> Self {
                match code {
                    $($code => Self::$variant,)*
                    _ => Self::Unsaid,
                }
            }

            /// What `status` prints of it.
            pub fn said(self) -> &'static str {
                match self {
                    $(Self::$variant => $word,)*
                    Self::Unsaid => "unsaid",
                }
            }
        }
    };
}

coded! {
    /// What the uploader is doing (M2.4c).
    UploadStateShown {
        /// This daemon does not upload.
        #[default]
        Off = 0, "off";
        /// No lease is held yet: nothing is uploaded.
        NoLease = 1, "no_lease";
        /// The lease is lost: nothing more is uploaded by this instance.
        LeaseLost = 2, "lease_lost";
        /// No cut to upload.
        Idle = 3, "idle";
        /// Checking a cut against head's row.
        Checking = 4, "checking";
        /// Reading a cut.
        Reading = 5, "reading";
        /// Syncing the copies a cut was read from.
        Syncing = 6, "syncing";
        /// Committing a cut.
        Committing = 7, "committing";
        /// Waiting after a step that failed or a commit given up.
        Backoff = 8, "backoff";
        /// The store kept a committed cut or, from M3.1c on, could not
        /// record a cut's base in the present map (S16 of #210's
        /// review): nothing more is uploaded by this instance.
        Stopped = 9, "stopped";
        /// Waiting after a whole cut went before its commit (M2.4f): no
        /// whole cut can be uploaded now.
        WholeLost = 10, "whole_lost";
        /// A `cache` volume's head does not descend from its base
        /// (M3.1c): nothing is uploaded nor evicted by this instance.
        NoDescent = 11, "no_descent";
        /// An encrypted volume's `sb/0` is neither `sb.copy` nor a
        /// verified successor of it (step 8 of the start, M4.5f): nothing
        /// is uploaded by this instance; the pool is still served.
        SbRefused = 12, "sb_refused";
        /// An encrypted volume's refs were refused by `refs.mark` (M4.5f
        /// step f4): nothing is uploaded until `accept-refs`.
        RefsRefused = 13, "refs_refused";
    }
}

coded! {
    /// The volume's lease, as the uploader holds it.
    LeaseShown {
        /// None held.
        #[default]
        None = 0, "none";
        /// Held.
        Held = 1, "held";
        /// Held, and the last renewal failed on object storage: the
        /// uploads go on under its epoch.
        Unsure = 2, "unsure";
        /// Lost, for the rest of this instance.
        Lost = 3, "lost";
    }
}

coded! {
    /// What the uploader's last check found.
    CheckedShown {
        /// No check yet.
        #[default]
        Unchecked = 0, "unchecked";
        /// The row and head held what the cut was made against.
        Matched = 1, "matched";
        /// A cut of part of the volume, and no row.
        NoRow = 2, "no_row";
        /// The row names another cut than the intent map's.
        NotTheBase = 3, "not_the_base";
        /// Head's commit is not the row's.
        HeadMoved = 4, "head_moved";
        /// The row cannot be read.
        Unreadable = 5, "unreadable";
        /// A cut of part of the volume, and a row of version 1 that names
        /// its base with head's group: the row names no commit (F1).
        RowV1 = 6, "row_v1";
        /// A `cache` volume's head does not descend from its base
        /// (M3.1c).
        NoDescent = 7, "no_descent";
    }
}

coded! {
    /// Whether a `cache` volume's eviction may go on, as the uploader's
    /// last check told the store (M3.1c).
    EvictionShown {
        /// Not told: a `complete` volume, or no check yet.
        #[default]
        NotTold = 0, "not_told";
        /// Allowed: head descends from the base.
        Allowed = 1, "allowed";
        /// Stopped: it does not.
        Stopped = 2, "stopped";
    }
}

coded! {
    /// Which hold a volume's oldest held write is in (M3.8, item 2).
    /// Nothing holds a write before M3.8's step 3; the free-space and
    /// ENOSPC holds are step 3's, on both policies, and the bound's is
    /// step 4's, on a bounded `cache` volume.
    HoldShown {
        /// No write is held.
        #[default]
        None = 0, "none";
        /// The bound's hold.
        Bound = 1, "bound";
        /// The free-space hold.
        FreeSpace = 2, "free_space";
        /// The ENOSPC hold.
        Enospc = 3, "enospc";
    }
}

coded! {
    /// Where hydration of a `cache` volume stands (M3.7, `serve
    /// --hydrate`).
    HydrateShown {
        /// Not asked for.
        #[default]
        Idle = 0, "idle";
        /// The walk goes on.
        Running = 1, "running";
        /// The walk is held (`cache_hydrate_hold` says by what).
        Held = 2, "held";
        /// Object storage is out of reach.
        Waiting = 3, "waiting";
        /// Every block is local and the volume file says `complete`.
        Promoted = 4, "promoted";
        /// The promotion failed: the volume is served on as `cache`.
        Stopped = 5, "stopped";
    }
}

/// A `cache` volume's count, bound and holds, as the status file says
/// them (M3 notes, "M3.8: design note", item 2). A daemon serving a
/// `complete` volume ([`CacheShown::volume`] false) writes as zeros all
/// but the held writes, the free space, the reserve, and
/// `zfs_dirty_data_max` and the floor the reserve comes from, which
/// both policies have (M3.8, step 3). Those of eviction and of the
/// fallback, `evictable` and `past_bound`, are M3.8's step 4's: a
/// daemon before it writes them as zeros. Eviction's running totals,
/// `evicted` and `passes`, are the twenty-fifth version's (step 4c): a
/// file of the twenty-fourth reads them as 0. Whether a scrub is passed
/// through, `scrub`, the blocks passed through, `passed`, and the
/// pass-through's expiries, `scrub_expired`, are the twenty-sixth
/// version's (step 6b): a file of an earlier one reads them as 0.
/// Hydration's, `hydrate` to `hydrate_filled`, are the twenty-seventh
/// version's (M3.7): a file of an earlier one reads them as 0, `idle`
/// and `none`. The blocks passed through at ENOSPC and the reads
/// answered from them, the longest a write was held and the fetches'
/// bytes under way are the twenty-eighth's (M3.9's preparation): a
/// file of an earlier one reads them as 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CacheShown {
    /// Whether the volume is a `cache` volume.
    pub volume: bool,
    /// The bound; 0 unbounded.
    pub bound: u64,
    /// `zfs_dirty_data_max` now; 0 not readable.
    pub dirty_data_max: u64,
    /// The floor *F*.
    pub floor: u64,
    /// Whether the bound is under the least bound with the floor now.
    pub under_floor: bool,
    /// N3's count of the image.
    pub used_image: u64,
    /// N3's count of the copies.
    pub used_copies: u64,
    /// N3's count of the state.
    pub used_state: u64,
    /// Bytes of candidates for eviction at the hand's last whole turn
    /// (0 before eviction).
    pub evictable: u64,
    /// Used less the bound, where above 0.
    pub overshoot: u64,
    /// The most overshoot since the start.
    pub overshoot_max: u64,
    /// Times the fallback was entered since the start.
    pub past_bound: u64,
    /// The oldest held write's hold.
    pub hold: HoldShown,
    /// Writes held now.
    pub writes_held: u64,
    /// The most writes held at once.
    pub writes_held_max: u64,
    /// The oldest held write's age, in milliseconds.
    pub held_oldest_ms: u64,
    /// Free bytes of the file system at the last `fstatfs`.
    pub fs_free: u64,
    /// The reserve.
    pub reserve: u64,
    /// Blocks present.
    pub present_blocks: u64,
    /// Slots of the present map in use.
    pub slots_used: u64,
    /// Fetches begun since the start.
    pub fetches: u64,
    /// Blocks filled since the start.
    pub filled: u64,
    /// Reads that waited for a fetch since the start.
    pub reads_waited: u64,
    /// Reads waiting now.
    pub reads_waiting: u64,
    /// Chunks evicted since the start (0 in a file of the twenty-fourth
    /// version).
    pub evicted: u64,
    /// Passes of eviction run since the start (0 in a file of the
    /// twenty-fourth version).
    pub passes: u64,
    /// Whether a scrub is passed through now (false in a file of the
    /// twenty-fifth version or before).
    pub scrub: bool,
    /// Blocks fetched while a scrub was passed through, and not stored,
    /// since the start (0 in a file of the twenty-fifth version or
    /// before).
    pub passed: u64,
    /// Times the pass-through ended because no `scrub running=yes`
    /// came for 90 s, since the start (0 in a file of the twenty-fifth
    /// version or before).
    pub scrub_expired: u64,
    /// Where hydration stands (`idle` in a file of the twenty-sixth
    /// version or before).
    pub hydrate: HydrateShown,
    /// What holds the walk, while `hydrate` is `held`.
    pub hydrate_hold: HoldShown,
    /// The walk's rate, bytes a second; 0 unlimited or not hydrating.
    pub hydrate_rate: u64,
    /// The volume's blocks local now; 0 not hydrating.
    pub hydrated: u64,
    /// The volume's blocks; 0 not hydrating.
    pub hydrate_total: u64,
    /// Blocks the walk asked for since the start.
    pub hydrate_fetched: u64,
    /// Blocks the walk's fetches filled since the start.
    pub hydrate_filled: u64,
    /// Blocks a fill that met ENOSPC passed through, since the start.
    pub enospc_passed: u64,
    /// The kernel's reads answered from them, since the start.
    pub enospc_reads: u64,
    /// The channel's reads answered from them, since the start.
    pub enospc_channel_reads: u64,
    /// The longest a write was held since the start, in milliseconds.
    pub held_longest_ms: u64,
    /// The bytes of the fetches under way now.
    pub fetching_bytes: u64,
    /// The most bytes of fetches under way at once since the start.
    pub fetching_bytes_max: u64,
}

coded! {
    /// How the last cut uploaded went up.
    RuleShown {
        /// None yet.
        #[default]
        None = 0, "none";
        /// A delta onto the cut the row named.
        Delta = 1, "delta";
        /// The whole volume.
        Whole = 2, "whole";
    }
}

/// The uploader's figures since this daemon started serving.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UploadFigures {
    /// Cuts committed.
    pub uploaded: u64,
    /// Among them, those that held the whole volume.
    pub uploaded_whole: u64,
    /// Their blocks.
    pub blocks: u64,
    /// Cuts the check found committed already.
    pub found_committed: u64,
    /// Cuts committed that had gone from the store before their release.
    pub not_held: u64,
    /// Among them, those the intent map names now.
    pub named: u64,
    /// Cuts committed that the store kept.
    pub kept: u64,
    /// Mismatches.
    pub mismatches: u64,
    /// The cuts they abandoned.
    pub abandoned_at_mismatch: u64,
    /// Cuts lost before their commit.
    pub lost: u64,
    /// Commits given up.
    pub gave_up: u64,
    /// Steps that failed on object storage.
    pub errors: u64,
    /// Among the blocks of the cuts committed, those written as zeros
    /// with nothing read (M2.4e). `None` in a file of a version before
    /// the seventeenth.
    pub zero_blocks: Option<u64>,
    /// Cuts found committed while head's group was not theirs, on which
    /// no publish is made (M2.5-1). `None` in a file of a version before
    /// the eighteenth.
    pub not_offered: Option<u64>,
    /// Among the cuts lost before their commit, those that held the
    /// whole volume (M2.4f). `None` in a file of a version before the
    /// nineteenth.
    pub lost_whole: Option<u64>,
    /// The times a `cache` volume's base was advanced (M3.1c). `None` in
    /// a file of a version before the twenty-third.
    pub bases_advanced: Option<u64>,
    /// Whether a `cache` volume's eviction may go on (M3.1c). `None` in
    /// a file of a version before the twenty-third.
    pub eviction: Option<EvictionShown>,
    /// Among the blocks of the cuts committed, those discarded after a
    /// write in the cut's epochs: holes whose read was saved (M4.2).
    /// `None` in a file of a version before the thirtieth.
    pub discard_saved_blocks: Option<u64>,
    /// Among the blocks of the cuts committed, those discarded and not
    /// written in the cut's epochs: holes over committed content (M4.2).
    /// `None` in a file of a version before the thirtieth.
    pub discard_holes: Option<u64>,
}

impl UploadFigures {
    fn fields(&self) -> [u64; 12] {
        [
            self.uploaded,
            self.uploaded_whole,
            self.blocks,
            self.found_committed,
            self.not_held,
            self.named,
            self.kept,
            self.mismatches,
            self.abandoned_at_mismatch,
            self.lost,
            self.gave_up,
            self.errors,
        ]
    }

    fn of(f: [u64; 12]) -> Self {
        Self {
            uploaded: f[0],
            uploaded_whole: f[1],
            blocks: f[2],
            found_committed: f[3],
            not_held: f[4],
            named: f[5],
            kept: f[6],
            mismatches: f[7],
            abandoned_at_mismatch: f[8],
            lost: f[9],
            gave_up: f[10],
            errors: f[11],
            zero_blocks: None,
            not_offered: None,
            lost_whole: None,
            bases_advanced: None,
            eviction: None,
            discard_saved_blocks: None,
            discard_holes: None,
        }
    }
}

/// The uploader, as the status file says it (M2.4c).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UploadShown {
    /// What it is doing.
    pub state: UploadStateShown,
    /// The cut under way; 0 where none is.
    pub cut: u64,
    /// While waiting, the wait as it began.
    pub wait_ms: u64,
    /// The lease.
    pub lease: LeaseShown,
    /// The epoch held, or the one of the holder that has the lease when
    /// it is lost (0 where not known).
    pub epoch: u64,
    /// While held, when the lease expires by the refs object's clock,
    /// in milliseconds since the Unix epoch.
    pub expires_unix_ms: u64,
    /// The figures.
    pub figures: UploadFigures,
    /// What the last check found.
    pub checked: CheckedShown,
    /// How the last cut uploaded went up.
    pub rule: RuleShown,
    /// Why there is no lease, or what the uploader waits after.
    pub why: Text,
    /// The holder the lease row names.
    pub holder: Text,
    /// The last step that failed on object storage.
    pub last_error: Text,
    /// The publishes (M2.5-2). `None` in a file of a version before the
    /// eighteenth.
    pub publish: Option<PublishShown>,
    /// The bytes PUT (M4.1). `None` in a file of a version before the
    /// twenty-ninth.
    pub bytes: Option<PutBytesShown>,
    /// The sweeps (M4.4). `None` in a file of a version before the
    /// thirty-first.
    pub sweeps: Option<SweepsShown>,
}

/// The uploader's sweeps of the volume's objects (M4.4, version 31):
/// the fields of [`SWEEP_KEYS`], in their order, the two coded ones
/// apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SweepsShown {
    /// Every field but `sweep_last_why` and `sweep_last_ended`, in the
    /// order of [`SWEEP_KEYS`] (those two read 0 here).
    pub fields: [u64; SWEEP_FIELDS],
    /// Why the last sweep was due.
    pub last_why: SweepWhyShown,
    /// How it ended.
    pub last_ended: SweepEndShown,
}

impl Default for SweepsShown {
    fn default() -> Self {
        Self {
            fields: [0; SWEEP_FIELDS],
            last_why: SweepWhyShown::default(),
            last_ended: SweepEndShown::default(),
        }
    }
}

/// The place of `sweep_last_why` among the sweeps' fields.
const SWEEP_WHY: usize = 13;
/// The place of `sweep_last_ended`.
const SWEEP_ENDED: usize = 14;

impl SweepsShown {
    /// The field `key` of [`SWEEP_KEYS`]; 0 for a key that is not one.
    pub fn get(&self, key: &str) -> u64 {
        SWEEP_KEYS
            .iter()
            .position(|k| *k == key)
            .map_or(0, |i| self.file_fields()[i])
    }

    /// Set the field `key` of [`SWEEP_KEYS`] (not a coded one).
    pub fn set(&mut self, key: &str, value: u64) {
        if let Some(i) = SWEEP_KEYS.iter().position(|k| *k == key) {
            if i != SWEEP_WHY && i != SWEEP_ENDED {
                self.fields[i] = value;
            }
        }
    }

    fn file_fields(&self) -> [u64; SWEEP_FIELDS] {
        let mut fields = self.fields;
        fields[SWEEP_WHY] = self.last_why.code();
        fields[SWEEP_ENDED] = self.last_ended.code();
        fields
    }

    fn of(fields: [u64; SWEEP_FIELDS]) -> Self {
        let mut plain = fields;
        plain[SWEEP_WHY] = 0;
        plain[SWEEP_ENDED] = 0;
        Self {
            fields: plain,
            last_why: SweepWhyShown::of(fields[SWEEP_WHY]),
            last_ended: SweepEndShown::of(fields[SWEEP_ENDED]),
        }
    }

    /// The value of `key` as `status` prints it and the metrics expose it.
    fn value(&self, i: usize) -> Value {
        match i {
            SWEEP_WHY => Value::Coded(self.last_why.code(), self.last_why.said()),
            SWEEP_ENDED => Value::Coded(self.last_ended.code(), self.last_ended.said()),
            _ => Value::Number(self.fields[i]),
        }
    }
}

coded! {
    /// Why the last sweep was due (M4.4).
    SweepWhyShown {
        /// No sweep yet.
        #[default]
        None = 0, "none";
        /// Forced through the channel.
        Forced = 1, "forced";
        /// Asked through the channel, past the floor.
        Asked = 2, "asked";
        /// The first, ten minutes after the lease was first held.
        First = 3, "first";
        /// The bytes PUT since the last.
        Growth = 4, "growth";
        /// A day after a retire no sweep had followed.
        Retire = 5, "retire";
    }
}

coded! {
    /// How the last sweep ended (M4.4).
    SweepEndShown {
        /// No sweep yet.
        #[default]
        None = 0, "none";
        /// Every DELETE made.
        Done = 1, "done";
        /// Refused before any DELETE.
        Refused = 2, "refused";
        /// Given up.
        GivenUp = 3, "given-up";
        /// Failed to begin.
        Failed = 4, "failed";
    }
}

/// The kinds the bytes PUT are split by, as the status names them.
pub const PUT_KINDS: [&str; 5] = ["segment", "node", "commit", "refs", "other"];

/// The bytes the daemon PUT to object storage since it started serving,
/// as the status file says them (M4.1, version 29; the table in the
/// [module docs](self)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PutBytesShown {
    /// Every byte offered, by kind ([`PUT_KINDS`]).
    pub put: [u64; 5],
    /// The committed cuts' bytes, by kind, without repeats.
    pub committed: [u64; 5],
    /// Earlier copies and lost races.
    pub lost_resent: u64,
    /// The attempts that ended before their commit.
    pub lost_cut: u64,
    /// The attempts a mismatch ended: 0 (a tripwire).
    pub abandoned: u64,
    /// The lease's PUTs.
    pub not_a_cut_lease: u64,
    /// The publishes' and retires' PUTs.
    pub not_a_cut_publish: u64,
    /// The SDK's resends of a cut's PUTs.
    pub sdk_extra_cut: u64,
    /// The SDK's resends of the lease's and the publishes' PUTs.
    pub sdk_extra_not_a_cut: u64,
    /// How the SDK's resends are counted: 0 not, 1 tagged, 2 untagged.
    pub sdk_interceptor: u64,
    /// The last cut committed; 0 before the first. Sampled.
    pub last_cut: u64,
    /// Its committed bytes, by kind. Sampled.
    pub last_cut_bytes: [u64; 5],
}

/// The bytes PUT as the file holds them, in its order, the reserved slot
/// 0.
fn put_bytes_fields(b: &PutBytesShown) -> [u64; PUT_BYTES_FIELDS] {
    let mut fields = [0u64; PUT_BYTES_FIELDS];
    let shown = put_bytes_shown(b);
    let (before, after) = shown.split_at(PUT_BYTES_RESERVED);
    fields[..PUT_BYTES_RESERVED].copy_from_slice(before);
    fields[PUT_BYTES_RESERVED + 1..].copy_from_slice(after);
    fields
}

/// The bytes PUT that are printed and exposed, in the file's order
/// without the reserved slot ([`PUT_BYTES_KEYS`]).
fn put_bytes_shown(b: &PutBytesShown) -> [u64; PUT_BYTES_SHOWN] {
    let mut fields = [0u64; PUT_BYTES_SHOWN];
    let rest = [
        b.lost_resent,
        b.lost_cut,
        b.abandoned,
        b.not_a_cut_lease,
        b.not_a_cut_publish,
        b.sdk_extra_cut,
        b.sdk_extra_not_a_cut,
        b.sdk_interceptor,
        b.last_cut,
    ];
    for (field, value) in fields.iter_mut().zip(
        b.put
            .iter()
            .chain(&b.committed)
            .chain(&rest)
            .chain(&b.last_cut_bytes),
    ) {
        *field = *value;
    }
    fields
}

/// The bytes PUT from the file's fields, in the order of
/// [`put_bytes_fields`]; the reserved slot is not read.
fn put_bytes_of(f: &[u64; PUT_BYTES_FIELDS]) -> PutBytesShown {
    let kinds = |at: usize| -> [u64; 5] { std::array::from_fn(|i| f[at + i]) };
    PutBytesShown {
        put: kinds(0),
        committed: kinds(5),
        lost_resent: f[10],
        lost_cut: f[11],
        abandoned: f[12],
        not_a_cut_lease: f[13],
        not_a_cut_publish: f[14],
        sdk_extra_cut: f[16],
        sdk_extra_not_a_cut: f[17],
        sdk_interceptor: f[18],
        last_cut: f[19],
        last_cut_bytes: kinds(20),
    }
}

/// What `status` prints of the bytes PUT, in the order of
/// [`put_bytes_shown`].
const PUT_BYTES_KEYS: [&str; PUT_BYTES_SHOWN] = [
    "put_bytes_segment",
    "put_bytes_node",
    "put_bytes_commit",
    "put_bytes_refs",
    "put_bytes_other",
    "committed_bytes_segment",
    "committed_bytes_node",
    "committed_bytes_commit",
    "committed_bytes_refs",
    "committed_bytes_other",
    "lost_resent_bytes",
    "lost_cut_bytes",
    "abandoned_bytes",
    "not_a_cut_lease_bytes",
    "not_a_cut_publish_bytes",
    "put_bytes_sdk_extra_cut",
    "put_bytes_sdk_extra_not_a_cut",
    "put_sdk_interceptor",
    "last_cut",
    "last_cut_bytes_segment",
    "last_cut_bytes_node",
    "last_cut_bytes_commit",
    "last_cut_bytes_refs",
    "last_cut_bytes_other",
];

/// The publishes since the daemon started serving, as the status file
/// says them (M2.5-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PublishShown {
    /// Requests accepted.
    pub accepted: u64,
    /// Snapshots published by this uploader.
    pub published: u64,
    /// Requests found published already in object storage.
    pub found: u64,
    /// Requests refused, at once or once looked up.
    pub refused: u64,
    /// Publishes dropped at their deadline.
    pub expired: u64,
    /// Publishes withdrawn.
    pub withdrawn: u64,
    /// Publishes pending at the uploader's last post.
    pub pending: u64,
    /// How long the oldest pending had pended then; 0 where none did.
    pub oldest_ms: u64,
    /// The last snapshot published or found: its cut's number; 0 before
    /// the first.
    pub last_cut: u64,
    /// Its transaction group; 0 before the first.
    pub last_group: u64,
    /// The oldest pending's name; empty where none pends.
    pub oldest: Text,
    /// The last snapshot's name; empty before the first.
    pub last: Text,
    /// The retires answered (M2.7b-2). `None` in a file of a version
    /// before the twentieth.
    pub retires: Option<RetiresShown>,
}

/// The retires the uploader answered since the daemon started serving,
/// as the status file says them (M2.7b-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RetiresShown {
    /// `snap/<t>` named the commit asked, and was retired.
    pub retired: u64,
    /// There was no `snap/<t>`.
    pub gone: u64,
    /// `snap/<t>` named another commit, and was left.
    pub other: u64,
}

coded! {
    /// The daemon's channel (M2.5-2).
    ChannelStateShown {
        /// None: the daemon did not reach serving.
        #[default]
        None = 0, "none";
        /// It answers through the uploader.
        Uploads = 1, "uploads";
        /// It refuses every request `no-upload`.
        NoUpload = 2, "no_upload";
        /// Its socket could not be made: the volume is served without it.
        Failed = 3, "failed";
    }
}

/// The daemon's channel, as the status file says it (M2.5-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChannelShown {
    /// What it is.
    pub state: ChannelStateShown,
    /// Requests answered, refusals included.
    pub answered: u64,
    /// Connections refused for their peer's user, before they were read.
    pub peer: u64,
    /// Requests refused as `version` or `malformed`.
    pub malformed: u64,
    /// Requests dropped, not handled, because their client had hung up
    /// by the time they were read whole. `None` in a file of a version
    /// before the twenty-first.
    pub hung_up: Option<u64>,
}

impl UploadShown {
    /// The state in words, as `status` prints it under `upload`: "no
    /// lease: why", "lease lost to H at epoch E", "why, retry in N s".
    pub fn said(&self) -> String {
        let cut = |doing: &str| {
            if self.cut == 0 {
                doing.to_string()
            } else {
                format!("{doing} cut {}", self.cut)
            }
        };
        match self.state {
            UploadStateShown::Off => "off: this daemon does not upload".to_string(),
            UploadStateShown::NoLease => format!("no lease: {}", self.why.said()),
            UploadStateShown::LeaseLost => {
                let holder = self.holder.said();
                if holder.is_empty() {
                    format!("lease lost at epoch {}", self.epoch)
                } else {
                    format!("lease lost to {holder} at epoch {}", self.epoch)
                }
            }
            UploadStateShown::Idle => "idle".to_string(),
            UploadStateShown::Checking => cut("checking"),
            UploadStateShown::Reading => cut("reading"),
            UploadStateShown::Syncing => cut("syncing the copies of"),
            UploadStateShown::Committing => cut("committing"),
            UploadStateShown::Backoff => format!(
                "{}, retry in {} s",
                self.why.said(),
                self.wait_ms.div_ceil(1000)
            ),
            // A daemon from before M3.2 gives no reason, and stopped
            // for a cut the store kept or, from M3.1c on, for a base the
            // present map could not record (S16 of #210's review): which
            // one is not known here.
            UploadStateShown::Stopped if self.why.said().is_empty() => {
                "stopped, with no reason given (a daemon from before M3.2), and nothing more is \
                 uploaded by this instance"
                    .to_string()
            }
            UploadStateShown::Stopped => format!(
                "stopped: {}, and nothing more is uploaded by this instance",
                self.why.said()
            ),
            UploadStateShown::NoDescent => format!(
                "no descent: {}; the way out is `skyzfsd rebase` (or `skyzfs-agent rebase`), \
                 --discard-local to take head's content or --keep-local to keep this volume's, \
                 with the volume stopped and its pool exported",
                self.why.said()
            ),
            UploadStateShown::WholeLost => format!(
                "{}: no whole cut can be uploaded now, next whole cut after a wait of {} s",
                self.why.said(),
                self.wait_ms.div_ceil(1000)
            ),
            UploadStateShown::SbRefused => format!(
                "superblock refused: {}; nothing is uploaded by this instance, and the pool is \
                 still served",
                self.why.said()
            ),
            UploadStateShown::RefsRefused => format!(
                "refs refused: {}; nothing is uploaded until skyzfsd accept-refs",
                self.why.said()
            ),
            UploadStateShown::Unsaid => "unsaid".to_string(),
        }
    }
}

/// The intent map, as the status file says it (`serve --hold-cuts`,
/// M2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IntentShown {
    /// What the start did with the map: [`CutStateShown::Off`] where
    /// the store keeps none, [`CutStateShown::TakenUp`] where it took
    /// the map up, [`CutStateShown::Begun`] where it began a new one.
    pub state: CutStateShown,
    /// The size of a region.
    pub region_bytes: u64,
    /// The volume's regions.
    pub regions: u64,
    /// The regions named now.
    pub named: u64,
    /// The regions named when the start took the map up, or every
    /// region where it began one.
    pub named_at_start: u64,
    /// The map's syncs on the write path, with their time.
    pub syncs: Spent,
    /// The writes and write-zeroes that waited for a sync of the map.
    pub waits: u64,
    /// The header's sync at each release (M2.4d). `None` in a file of a
    /// version before the sixteenth.
    pub header: Option<HeaderSyncShown>,
}

/// Whether the intent map's header is synced at each release, and the
/// syncs begun for it (M2.4d; on unless `serve --no-intent-header-sync`
/// is given, since Q7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HeaderSyncShown {
    /// Whether it is synced.
    pub on: bool,
    /// The syncs of the map begun for a header with no write waiting,
    /// with their time from begin to end.
    pub syncs: Spent,
}

/// The held cuts, as the status file says them (`serve --hold-cuts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HeldShown {
    /// Whether the store holds cuts, and what its start did.
    pub state: CutStateShown,
    /// The cuts held now.
    pub held: u64,
    /// The bytes their copies take now.
    pub copied: u64,
    /// The bound on the copies.
    pub bound: u64,
    /// The cuts abandoned at the bound or let go at a copy that could
    /// not be made.
    pub abandoned: u64,
    /// The cuts replaced before they were uploaded, since this daemon
    /// started serving. `None` in a file of a version before the
    /// fifteenth.
    pub replaced: Option<u64>,
    /// The image's holes as the cut state holds them (M2.4e). `None` in
    /// a file of a version before the seventeenth.
    pub holes: Option<HolesShown>,
}

/// The image's holes as the cut state holds them (M2.4e).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HolesShown {
    /// Whether the set holds.
    pub state: CutHolesShown,
    /// The chunks of [`HOLE_CHUNK_BYTES`] it named as holes when the cut
    /// state began: kept once the set is dropped, and 0 where none was
    /// taken.
    pub chunks: u64,
}

/// The size of a hole chunk, as `cut_hole_chunks` counts them: 64 KiB.
pub const HOLE_CHUNK_BYTES: u64 = skyzfs_local::inplace::HOLE_BLOCKS * skyzfs_blk::BLOCK_SIZE;

/// Whether the cut state holds the image's holes (M2.4e).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CutHolesShown {
    /// It holds none.
    #[default]
    None,
    /// The set holds: a block of a hole chunk that nothing wrote reads
    /// as zeros in the first cut.
    Held,
    /// The set was dropped once the first cut was uploaded or let go.
    Dropped,
    /// The file holds a value this version does not know.
    Unsaid,
}

impl CutHolesShown {
    fn code(self) -> u64 {
        match self {
            Self::None => 0,
            Self::Held => 1,
            Self::Dropped => 2,
            Self::Unsaid => u64::MAX,
        }
    }

    fn of(code: u64) -> Self {
        match code {
            0 => Self::None,
            1 => Self::Held,
            2 => Self::Dropped,
            _ => Self::Unsaid,
        }
    }

    /// What `status` prints of it.
    pub fn said(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Held => "held",
            Self::Dropped => "dropped",
            Self::Unsaid => "unsaid",
        }
    }
}

/// Whether the store holds cuts, and what its start did with the state
/// it found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CutStateShown {
    /// The store holds no cut.
    #[default]
    Off,
    /// The start took the state up: the cuts it held are held still.
    TakenUp,
    /// The start began a new state, which counts the whole volume as
    /// changed.
    Begun,
    /// The file holds a value this version does not know.
    Unsaid,
}

impl CutStateShown {
    fn code(self) -> u64 {
        match self {
            Self::Off => 0,
            Self::TakenUp => 1,
            Self::Begun => 2,
            Self::Unsaid => u64::MAX,
        }
    }

    fn of(code: u64) -> Self {
        match code {
            0 => Self::Off,
            1 => Self::TakenUp,
            2 => Self::Begun,
            _ => Self::Unsaid,
        }
    }

    /// What `status` prints of it.
    pub fn said(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::TakenUp => "taken_up",
            Self::Begun => "begun",
            Self::Unsaid => "unsaid",
        }
    }
}

/// How write-zeroes reach the home image, as the status file says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ZeroesShown {
    /// The file does not say: it holds a value this version does not
    /// know (3 was the log store's, for blocks larger than its write
    /// unit).
    #[default]
    Unsaid,
    /// None has been applied since the daemon started serving.
    Untried,
    /// Their ranges are deallocated: nothing is written for them. Only
    /// a test build's I/O through the kernel's cache.
    Deallocated,
    /// Zeros are written through the kernel's cache: the file system
    /// cannot deallocate. Only a test build's I/O through the cache.
    Written,
    /// Zeros are written by direct I/O: the in-place store, where a
    /// deallocated range would make the next writes to it allocate
    /// again.
    WrittenDirect,
}

impl ZeroesShown {
    fn code(self) -> u64 {
        match self {
            Self::Untried => 0,
            Self::Deallocated => 1,
            Self::Written => 2,
            Self::WrittenDirect => 4,
            Self::Unsaid => u64::MAX,
        }
    }

    fn of(code: u64) -> Self {
        match code {
            0 => Self::Untried,
            1 => Self::Deallocated,
            2 => Self::Written,
            4 => Self::WrittenDirect,
            _ => Self::Unsaid,
        }
    }

    /// Its word for the metrics endpoint ([`exposition`]).
    fn word(self) -> &'static str {
        match self {
            Self::Unsaid => "unsaid",
            Self::Untried => "untried",
            Self::Deallocated => "deallocated",
            Self::Written => "written",
            Self::WrittenDirect => "written_direct",
        }
    }

    /// The report's words, or none where the file does not say.
    fn said(self) -> Option<&'static str> {
        match self {
            Self::Unsaid => None,
            Self::Untried => Some("not yet: none applied since this daemon started serving"),
            Self::Deallocated => Some(
                "deallocated in the home image: nothing is written for them (a test build's \
                 I/O through the kernel's cache)",
            ),
            Self::Written => Some(
                "written as zeros through the kernel's cache: the file system of the volume's \
                 directory cannot deallocate (a test build's I/O through the cache)",
            ),
            Self::WrittenDirect => Some(
                "written as zeros by direct I/O: the in-place store does not deallocate, since \
                 the next writes to a deallocated range would allocate it again, and a \
                 write-zeroes takes as long as writing its zeros",
            ),
        }
    }
}

/// The keys of the pump's times in `status`, in the file's order. All
/// are nanoseconds but the three counts. A key ending in `_max_ns` is
/// the longest since the daemon started serving; every other value only
/// grows, and a script takes the difference of two looks. Through
/// version 10 they were printed as `time_pump_*`, with their values for
/// the in-place store too, among the log store's `time_*` keys, which
/// that store left at zero. Version 11 drops the log store's keys and
/// prints the pump's as `pump_*`: the benchmark reads them under the
/// new names on a version 11 file (M2.T0b). Version 12 drops the four
/// `pump_taken_*` keys, whatever version the file is: they were 0 since
/// the log store was removed. A reader of version 11 that took the
/// difference of `pump_commit_*` and `pump_taken_*` gets the same
/// number from `pump_commit_*` alone.
pub const PUMP_KEYS: [&str; PUMP_FIELDS] = [
    "pump_submit_count",
    "pump_submit_ns",
    "pump_submit_max_ns",
    "pump_commit_read_count",
    "pump_commit_read_ns",
    "pump_commit_read_max_ns",
    "pump_commit_other_count",
    "pump_commit_other_ns",
    "pump_commit_other_max_ns",
];

/// The number of 8-byte fields the pump's times take.
const PUMP_FIELDS: usize = 9;

/// The pump's times in the file's order: see the table at the top.
fn pump_fields(pump: &PumpTiming) -> [u64; PUMP_FIELDS] {
    let mut fields = [0u64; PUMP_FIELDS];
    let mut at = 0;
    let mut put = |value: u64| {
        fields[at] = value;
        at += 1;
    };
    for spent in [pump.to_submit, pump.read_to_commit, pump.other_to_commit] {
        put(spent.count);
        put(spent.sum_ns);
        put(spent.max_ns);
    }
    fields
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut field = [0u8; 8];
    field.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(field)
}

fn encode(status: &Status) -> [u8; LEN] {
    let mut bytes = [0u8; LEN];
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..12].copy_from_slice(&status.pid.to_le_bytes());
    bytes[12..14].copy_from_slice(&status.queues.to_le_bytes());
    bytes[14..16].copy_from_slice(&status.depth.to_le_bytes());
    bytes[16..32].copy_from_slice(&status.boot);
    bytes[32..48].copy_from_slice(&status.identity);
    let c = &status.counters;
    let shown = &status.shown;
    let q = shown.io_queue.unwrap_or_default();
    let cuts = shown.cuts.unwrap_or_default();
    let held = shown.held.unwrap_or_default();
    let intent = shown.intent.unwrap_or_default();
    let upload = shown.upload.unwrap_or_default();
    let fields = [
        status.written_ms,
        c.reads,
        c.writes,
        c.flushes,
        c.discards,
        c.write_zeroes,
        c.refused,
        c.in_flight,
        status.failures,
        status.first_write_copies,
        status.start_ms,
        shown.zeroes.code(),
    ];
    let after = [
        q.threads,
        q.in_flight,
        q.waiting,
        q.waited,
        q.in_flight_max,
        q.waiting_max,
        c.commands_aborted,
        c.commands_failed,
        // The last command's failure, in the field's first 4 bytes.
        u64::from(u32::from_le_bytes(c.last_command_failure.to_le_bytes())),
        cuts.count,
        cuts.newest.map_or(0, |cut| cut.group),
        cuts.newest.map_or(0, |cut| if cut.itself { 1 } else { 2 }),
        held.state.code(),
        held.held,
        held.copied,
        held.bound,
        held.abandoned,
        intent.state.code(),
        intent.region_bytes,
        intent.regions,
        intent.named,
        intent.named_at_start,
        intent.syncs.count,
        intent.syncs.sum_ns,
        intent.syncs.max_ns,
        intent.waits,
        upload.state.code(),
        upload.cut,
        upload.wait_ms,
        upload.lease.code(),
        upload.epoch,
        upload.expires_unix_ms,
    ];
    let figures = upload.figures.fields();
    let last = [upload.checked.code(), upload.rule.code()];
    let pump = pump_fields(&shown.pump);
    for (i, field) in fields
        .iter()
        .chain(&pump)
        .chain(&after)
        .chain(&figures)
        .chain(&last)
        .enumerate()
    {
        bytes[48 + 8 * i..56 + 8 * i].copy_from_slice(&field.to_le_bytes());
    }
    for (at, text) in [
        (584, upload.why),
        (712, upload.holder),
        (840, upload.last_error),
    ] {
        bytes[at..at + TEXT].copy_from_slice(&text.0);
    }
    bytes[968..976].copy_from_slice(&held.replaced.unwrap_or(0).to_le_bytes());
    let header = intent.header.unwrap_or_default();
    for (i, field) in [
        u64::from(header.on),
        header.syncs.count,
        header.syncs.sum_ns,
        header.syncs.max_ns,
    ]
    .iter()
    .enumerate()
    {
        bytes[976 + 8 * i..984 + 8 * i].copy_from_slice(&field.to_le_bytes());
    }
    let holes = held.holes.unwrap_or_default();
    for (i, field) in [
        holes.state.code(),
        holes.chunks,
        upload.figures.zero_blocks.unwrap_or(0),
    ]
    .iter()
    .enumerate()
    {
        bytes[1008 + 8 * i..1016 + 8 * i].copy_from_slice(&field.to_le_bytes());
    }
    let publish = upload.publish.unwrap_or_default();
    for (i, field) in [
        upload.figures.not_offered.unwrap_or(0),
        publish.accepted,
        publish.published,
        publish.found,
        publish.refused,
        publish.expired,
        publish.withdrawn,
        publish.pending,
        publish.oldest_ms,
        publish.last_cut,
        publish.last_group,
    ]
    .iter()
    .enumerate()
    {
        bytes[1032 + 8 * i..1040 + 8 * i].copy_from_slice(&field.to_le_bytes());
    }
    for (at, text) in [(1120, publish.oldest), (1248, publish.last)] {
        bytes[at..at + TEXT].copy_from_slice(&text.0);
    }
    let channel = shown.channel.unwrap_or_default();
    for (i, field) in [
        channel.state.code(),
        channel.answered,
        channel.peer,
        channel.malformed,
    ]
    .iter()
    .enumerate()
    {
        bytes[1376 + 8 * i..1384 + 8 * i].copy_from_slice(&field.to_le_bytes());
    }
    bytes[1408..1416].copy_from_slice(&upload.figures.lost_whole.unwrap_or(0).to_le_bytes());
    let retires = publish.retires.unwrap_or_default();
    for (i, field) in [retires.retired, retires.gone, retires.other]
        .iter()
        .enumerate()
    {
        bytes[1416 + 8 * i..1424 + 8 * i].copy_from_slice(&field.to_le_bytes());
    }
    bytes[1440..1448].copy_from_slice(&channel.hung_up.unwrap_or(0).to_le_bytes());
    bytes[1448..1456].copy_from_slice(&c.stop_left.to_le_bytes());
    bytes[1456..1464].copy_from_slice(&upload.figures.bases_advanced.unwrap_or(0).to_le_bytes());
    bytes[1464..1472].copy_from_slice(
        &upload
            .figures
            .eviction
            .unwrap_or_default()
            .code()
            .to_le_bytes(),
    );
    let cache = cache_fields(&shown.cache.unwrap_or_default());
    for (i, field) in cache.iter().enumerate() {
        let at = CACHE_AT + 8 * i;
        bytes[at..at + 8].copy_from_slice(&field.to_le_bytes());
    }
    bytes[HELD_MAX_AT..HELD_MAX_AT + 8].copy_from_slice(&c.in_flight_max.to_le_bytes());
    let put = put_bytes_fields(&upload.bytes.unwrap_or_default());
    for (i, field) in put.iter().enumerate() {
        let at = PUT_BYTES_AT + 8 * i;
        bytes[at..at + 8].copy_from_slice(&field.to_le_bytes());
    }
    let f = &upload.figures;
    bytes[DISCARD_SAVED_AT..DISCARD_SAVED_AT + 8]
        .copy_from_slice(&f.discard_saved_blocks.unwrap_or(0).to_le_bytes());
    let discards = shown.discards.unwrap_or_default();
    for (i, field) in [
        f.discard_holes.unwrap_or(0),
        discards.ops,
        discards.blocks,
        discards.start_whole,
    ]
    .iter()
    .enumerate()
    {
        let at = DISCARDS_AT + 8 * i;
        bytes[at..at + 8].copy_from_slice(&field.to_le_bytes());
    }
    let sweeps = upload.sweeps.unwrap_or_default().file_fields();
    for (i, field) in sweeps.iter().enumerate() {
        let at = SWEEPS_AT + 8 * i;
        bytes[at..at + 8].copy_from_slice(&field.to_le_bytes());
    }
    let encryption = shown.encryption.unwrap_or_default();
    for (i, field) in encryption.fields.iter().enumerate() {
        let at = ENCRYPTION_AT + 8 * i;
        bytes[at..at + 8].copy_from_slice(&field.to_le_bytes());
    }
    let imports = shown.imports.unwrap_or_default().fields();
    for (i, (_, field)) in imports.iter().enumerate() {
        let at = IMPORTS_AT + 8 * i;
        bytes[at..at + 8].copy_from_slice(&field.to_le_bytes());
    }
    bytes
}

/// A `cache` volume's part as the file holds it, in its order.
fn cache_fields(cache: &CacheShown) -> [u64; CACHE_FIELDS] {
    [
        u64::from(cache.volume),
        cache.bound,
        cache.dirty_data_max,
        cache.floor,
        u64::from(cache.under_floor),
        cache.used_image,
        cache.used_copies,
        cache.used_state,
        cache.evictable,
        cache.overshoot,
        cache.overshoot_max,
        cache.past_bound,
        cache.hold.code(),
        cache.writes_held,
        cache.writes_held_max,
        cache.held_oldest_ms,
        cache.fs_free,
        cache.reserve,
        cache.present_blocks,
        cache.slots_used,
        cache.fetches,
        cache.filled,
        cache.reads_waited,
        cache.reads_waiting,
        cache.evicted,
        cache.passes,
        u64::from(cache.scrub),
        cache.passed,
        cache.scrub_expired,
        cache.hydrate.code(),
        cache.hydrate_hold.code(),
        cache.hydrate_rate,
        cache.hydrated,
        cache.hydrate_total,
        cache.hydrate_fetched,
        cache.hydrate_filled,
        cache.enospc_passed,
        cache.enospc_reads,
        cache.enospc_channel_reads,
        cache.held_longest_ms,
        cache.fetching_bytes,
        cache.fetching_bytes_max,
    ]
}

/// A `cache` volume's part from the file's fields, in the order of
/// [`cache_fields`]. A flag is set only at 1.
fn cache_of(fields: &[u64; CACHE_FIELDS]) -> CacheShown {
    CacheShown {
        volume: fields[0] == 1,
        bound: fields[1],
        dirty_data_max: fields[2],
        floor: fields[3],
        under_floor: fields[4] == 1,
        used_image: fields[5],
        used_copies: fields[6],
        used_state: fields[7],
        evictable: fields[8],
        overshoot: fields[9],
        overshoot_max: fields[10],
        past_bound: fields[11],
        hold: HoldShown::of(fields[12]),
        writes_held: fields[13],
        writes_held_max: fields[14],
        held_oldest_ms: fields[15],
        fs_free: fields[16],
        reserve: fields[17],
        present_blocks: fields[18],
        slots_used: fields[19],
        fetches: fields[20],
        filled: fields[21],
        reads_waited: fields[22],
        reads_waiting: fields[23],
        evicted: fields[24],
        passes: fields[25],
        scrub: fields[26] == 1,
        passed: fields[27],
        scrub_expired: fields[28],
        hydrate: HydrateShown::of(fields[29]),
        hydrate_hold: HoldShown::of(fields[30]),
        hydrate_rate: fields[31],
        hydrated: fields[32],
        hydrate_total: fields[33],
        hydrate_fetched: fields[34],
        hydrate_filled: fields[35],
        enospc_passed: fields[36],
        enospc_reads: fields[37],
        enospc_channel_reads: fields[38],
        held_longest_ms: fields[39],
        fetching_bytes: fields[40],
        fetching_bytes_max: fields[41],
    }
}

/// Where the fields this version keeps lie in a file of the eighth,
/// ninth or tenth version.
mod tenth {
    pub(super) const FAILURES: usize = 120;
    pub(super) const FIRST_WRITE_COPIES: usize = 128;
    pub(super) const START_MS: usize = 168;
    pub(super) const ZEROES: usize = 192;
    /// The pump's times: three times three fields. The time to the
    /// taking, at 1440, is not read.
    pub(super) const PUMP: usize = 1336;
    pub(super) const IO_QUEUE: usize = 1960;
    pub(super) const COMMANDS: usize = 2008;
}

/// The pump's times from `fields`, in the order of [`pump_fields`].
fn pump_of(fields: &[u64; PUMP_FIELDS]) -> PumpTiming {
    let spent = |at: usize| Spent {
        count: fields[at],
        sum_ns: fields[at + 1],
        max_ns: fields[at + 2],
    };
    PumpTiming {
        to_submit: spent(0),
        read_to_commit: spent(3),
        other_to_commit: spent(6),
    }
}

fn decode(bytes: &[u8]) -> Option<Status> {
    let is = |len: usize, magic: &[u8; 8]| bytes.len() == len && &bytes[..8] == magic;
    let version = if is(LEN, MAGIC) {
        33
    } else if is(THIRTY_SECOND_LEN, THIRTY_SECOND_MAGIC) {
        32
    } else if is(THIRTY_FIRST_LEN, THIRTY_FIRST_MAGIC) {
        31
    } else if is(THIRTIETH_LEN, THIRTIETH_MAGIC) {
        30
    } else if is(TWENTY_NINTH_LEN, TWENTY_NINTH_MAGIC) {
        29
    } else if is(TWENTY_EIGHTH_LEN, TWENTY_EIGHTH_MAGIC) {
        28
    } else if is(TWENTY_SEVENTH_LEN, TWENTY_SEVENTH_MAGIC) {
        27
    } else if is(TWENTY_SIXTH_LEN, TWENTY_SIXTH_MAGIC) {
        26
    } else if is(TWENTY_FIFTH_LEN, TWENTY_FIFTH_MAGIC) {
        25
    } else if is(TWENTY_FOURTH_LEN, TWENTY_FOURTH_MAGIC) {
        24
    } else if is(TWENTY_THIRD_LEN, TWENTY_THIRD_MAGIC) {
        23
    } else if is(TWENTY_SECOND_LEN, TWENTY_SECOND_MAGIC) {
        22
    } else if is(TWENTY_FIRST_LEN, TWENTY_FIRST_MAGIC) {
        21
    } else if is(TWENTIETH_LEN, TWENTIETH_MAGIC) {
        20
    } else if is(NINETEENTH_LEN, NINETEENTH_MAGIC) {
        19
    } else if is(EIGHTEENTH_LEN, EIGHTEENTH_MAGIC) {
        18
    } else if is(SEVENTEENTH_LEN, SEVENTEENTH_MAGIC) {
        17
    } else if is(SIXTEENTH_LEN, SIXTEENTH_MAGIC) {
        16
    } else if is(FIFTEENTH_LEN, FIFTEENTH_MAGIC) {
        15
    } else if is(FOURTEENTH_LEN, FOURTEENTH_MAGIC) {
        14
    } else if is(THIRTEENTH_LEN, THIRTEENTH_MAGIC) {
        13
    } else if is(TWELFTH_LEN, TWELFTH_MAGIC) {
        12
    } else if is(ELEVENTH_LEN, ELEVENTH_MAGIC) {
        11
    } else if is(TENTH_LEN, TENTH_MAGIC) {
        10
    } else if is(NINTH_LEN, NINTH_MAGIC) {
        9
    } else if is(EIGHTH_LEN, EIGHTH_MAGIC) {
        8
    } else {
        return None;
    };
    let mut boot = [0u8; 16];
    boot.copy_from_slice(&bytes[16..32]);
    let mut identity = [0u8; 16];
    identity.copy_from_slice(&bytes[32..48]);
    // Up to the counters, every version has the same places.
    let mut counters = Counters {
        reads: u64_at(bytes, 56),
        writes: u64_at(bytes, 64),
        flushes: u64_at(bytes, 72),
        discards: u64_at(bytes, 80),
        write_zeroes: u64_at(bytes, 88),
        refused: u64_at(bytes, 96),
        in_flight: u64_at(bytes, 104),
        ..Counters::default()
    };
    let field = |at: usize| u64_at(bytes, at);
    let failure_at =
        |at: usize| i32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let (failures, first_write_copies, start_ms, shown) = if version >= 11 {
        let pump: [u64; PUMP_FIELDS] = std::array::from_fn(|i| field(144 + 8 * i));
        // After the pump's times: the eleventh's fields lie later.
        let after = |at: usize| {
            if version == 11 {
                at + ELEVENTH_SHIFT
            } else {
                at
            }
        };
        counters.commands_aborted = field(after(264));
        counters.commands_failed = field(after(272));
        counters.last_command_failure = failure_at(after(280));
        if version >= 22 {
            counters.stop_left = field(1448);
        }
        if version >= 28 {
            counters.in_flight_max = field(HELD_MAX_AT);
        }
        let count = field(after(288));
        let cuts = CutsShown {
            count,
            // The eleventh version does not say whether the newest cut
            // opens as itself: read as not, and `status` prints nothing
            // of it for that version.
            newest: (count > 0).then(|| Cut {
                number: count,
                group: field(after(296)),
                itself: version >= 12 && field(304) == 1,
            }),
        };
        let held = (version >= 13).then(|| HeldShown {
            state: CutStateShown::of(field(312)),
            held: field(320),
            copied: field(328),
            bound: field(336),
            abandoned: field(344),
            replaced: (version >= 15).then(|| field(968)),
            holes: (version >= 17).then(|| HolesShown {
                state: CutHolesShown::of(field(1008)),
                chunks: field(1016),
            }),
        });
        let intent = (version >= 14).then(|| IntentShown {
            state: CutStateShown::of(field(352)),
            region_bytes: field(360),
            regions: field(368),
            named: field(376),
            named_at_start: field(384),
            syncs: Spent {
                count: field(392),
                sum_ns: field(400),
                max_ns: field(408),
            },
            waits: field(416),
            header: (version >= 16).then(|| HeaderSyncShown {
                on: field(976) == 1,
                syncs: Spent {
                    count: field(984),
                    sum_ns: field(992),
                    max_ns: field(1000),
                },
            }),
        });
        let upload = (version >= 15).then(|| UploadShown {
            state: UploadStateShown::of(field(424)),
            cut: field(432),
            wait_ms: field(440),
            lease: LeaseShown::of(field(448)),
            epoch: field(456),
            expires_unix_ms: field(464),
            figures: UploadFigures {
                zero_blocks: (version >= 17).then(|| field(1024)),
                not_offered: (version >= 18).then(|| field(1032)),
                lost_whole: (version >= 19).then(|| field(1408)),
                bases_advanced: (version >= 23).then(|| field(1456)),
                eviction: (version >= 23).then(|| EvictionShown::of(field(1464))),
                discard_saved_blocks: (version >= 30).then(|| field(DISCARD_SAVED_AT)),
                discard_holes: (version >= 30).then(|| field(DISCARDS_AT)),
                ..UploadFigures::of(std::array::from_fn(|i| field(472 + 8 * i)))
            },
            checked: CheckedShown::of(field(568)),
            rule: RuleShown::of(field(576)),
            why: Text::of(&bytes[584..]),
            holder: Text::of(&bytes[712..]),
            last_error: Text::of(&bytes[840..]),
            publish: (version >= 18).then(|| PublishShown {
                accepted: field(1040),
                published: field(1048),
                found: field(1056),
                refused: field(1064),
                expired: field(1072),
                withdrawn: field(1080),
                pending: field(1088),
                oldest_ms: field(1096),
                last_cut: field(1104),
                last_group: field(1112),
                oldest: Text::of(&bytes[1120..]),
                last: Text::of(&bytes[1248..]),
                retires: (version >= 20).then(|| RetiresShown {
                    retired: field(1416),
                    gone: field(1424),
                    other: field(1432),
                }),
            }),
            bytes: (version >= 29)
                .then(|| put_bytes_of(&std::array::from_fn(|i| field(PUT_BYTES_AT + 8 * i)))),
            sweeps: (version >= 31)
                .then(|| SweepsShown::of(std::array::from_fn(|i| field(SWEEPS_AT + 8 * i)))),
        });
        let channel = (version >= 18).then(|| ChannelShown {
            state: ChannelStateShown::of(field(1376)),
            answered: field(1384),
            peer: field(1392),
            malformed: field(1400),
            hung_up: (version >= 21).then(|| field(1440)),
        });
        let shown = StoreShown {
            zeroes: ZeroesShown::of(field(136)),
            pump: pump_of(&pump),
            io_queue: Some(io_queue_at(bytes, after(216))),
            cuts: Some(cuts),
            held,
            intent,
            upload,
            channel,
            // The twenty-fourth version's part ends before the chunks
            // evicted: they and the passes read as 0; the twenty-fifth's
            // before the scrub: it, the blocks passed and the expiries
            // read as 0; the twenty-sixth's before hydration: its seven
            // read as 0; the twenty-seventh's before the ENOSPC
            // pass-through's counts and G2's figures: they read as 0.
            cache: (version >= 24).then(|| {
                let fields = match version {
                    24 => TWENTY_FOURTH_CACHE_FIELDS,
                    25 => TWENTY_FIFTH_CACHE_FIELDS,
                    26 => TWENTY_SIXTH_CACHE_FIELDS,
                    27 => TWENTY_SEVENTH_CACHE_FIELDS,
                    _ => CACHE_FIELDS,
                };
                cache_of(&std::array::from_fn(|i| {
                    if i < fields {
                        field(CACHE_AT + 8 * i)
                    } else {
                        0
                    }
                }))
            }),
            discards: (version >= 30).then(|| DiscardsShown {
                ops: field(DISCARDS_AT + 8),
                blocks: field(DISCARDS_AT + 16),
                start_whole: field(DISCARDS_AT + 24),
            }),
            encryption: (version >= 32).then(|| EncryptionShown {
                fields: std::array::from_fn(|i| field(ENCRYPTION_AT + 8 * i)),
            }),
            imports: (version >= 33).then(|| ImportsShown {
                older: field(IMPORTS_AT),
                other: field(IMPORTS_AT + 8),
                unseen: field(IMPORTS_AT + 16),
                checkpoint: field(IMPORTS_AT + 24),
            }),
        };
        (field(112), field(120), field(128), shown)
    } else {
        let pump: [u64; PUMP_FIELDS] = std::array::from_fn(|i| field(tenth::PUMP + 8 * i));
        if version == 10 {
            counters.commands_aborted = field(tenth::COMMANDS);
            counters.commands_failed = field(tenth::COMMANDS + 8);
            counters.last_command_failure = failure_at(tenth::COMMANDS + 16);
        }
        let shown = StoreShown {
            zeroes: ZeroesShown::of(field(tenth::ZEROES)),
            pump: pump_of(&pump),
            io_queue: (version >= 9).then(|| io_queue_at(bytes, tenth::IO_QUEUE)),
            cuts: None,
            held: None,
            intent: None,
            upload: None,
            channel: None,
            cache: None,
            discards: None,
            encryption: None,
            imports: None,
        };
        (
            field(tenth::FAILURES),
            field(tenth::FIRST_WRITE_COPIES),
            field(tenth::START_MS),
            shown,
        )
    };
    Some(Status {
        version,
        pid: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
        queues: u16::from_le_bytes([bytes[12], bytes[13]]),
        depth: u16::from_le_bytes([bytes[14], bytes[15]]),
        boot,
        identity,
        written_ms: field(48),
        counters,
        failures,
        first_write_copies,
        start_ms,
        shown,
    })
}

/// The I/O threads' queue, six fields from `at`.
fn io_queue_at(bytes: &[u8], at: usize) -> IoQueue {
    IoQueue {
        threads: u64_at(bytes, at),
        in_flight: u64_at(bytes, at + 8),
        waiting: u64_at(bytes, at + 16),
        waited: u64_at(bytes, at + 24),
        in_flight_max: u64_at(bytes, at + 32),
        waiting_max: u64_at(bytes, at + 40),
    }
}

/// Whether `bytes` are a whole file of a version before the eighth,
/// which is read as no status: by its length and its magic.
fn is_older(bytes: &[u8]) -> bool {
    const OLDER: [(usize, &[u8; 8]); 7] = [
        (1856, b"SKYZSTA7"),
        (1584, b"SKYZSTA6"),
        (1424, b"SKYZSTA5"),
        (200, b"SKYZSTA4"),
        (192, b"SKYZSTA3"),
        (144, b"SKYZSTA2"),
        (128, b"SKYZSTA1"),
    ];
    OLDER
        .iter()
        .any(|(len, magic)| bytes.len() == *len && &bytes[..8] == *magic)
}

/// Read the file at `path`. `Ok(None)` if there is none, or one of a
/// version before the eighth. Any other file that is not a whole record
/// is an error.
pub fn read(path: &Path) -> io::Result<Option<Status>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if is_older(&bytes) {
        return Ok(None);
    }
    decode(&bytes)
        .map(Some)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a status file"))
}

/// Put `status` at `path`: whole under another name, then renamed. Not
/// synced.
pub fn write(path: &Path, status: &Status) -> io::Result<()> {
    let mut beside = PathBuf::from(path).into_os_string();
    beside.push(".new");
    let beside = PathBuf::from(beside);
    fs::File::create(&beside)?.write_all(&encode(status))?;
    fs::rename(&beside, path)
}

/// Parse the first field of `/proc/uptime` into milliseconds.
pub fn parse_uptime(text: &str) -> Option<u64> {
    let first = text.split_whitespace().next()?;
    let (seconds, fraction) = first.split_once('.').unwrap_or((first, ""));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(seconds) || !(fraction.is_empty() || digits(fraction)) {
        return None;
    }
    let mut millis = format!("{fraction:0<3}");
    millis.truncate(3);
    let whole = seconds.parse::<u64>().ok()?.checked_mul(1000)?;
    whole.checked_add(millis.parse::<u64>().ok()?)
}

/// Milliseconds since boot, as the kernel tells them.
pub fn uptime_ms() -> io::Result<u64> {
    let text = fs::read_to_string("/proc/uptime")?;
    parse_uptime(&text)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "/proc/uptime is not a time"))
}

/// When the file is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Not until the counters change.
    Never,
    /// Now.
    Now,
    /// At this time, in the caller's milliseconds.
    At(u64),
}

/// Defects, for the tests that show each rule is tested.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Mutants(pub(crate) u32);

impl Mutants {
    /// A change that comes within the interval of the last write is
    /// written only when another change follows.
    pub(crate) const NEEDS_ANOTHER_CHANGE: u32 = 1 << 0;
    /// The file is written every interval, changed or not.
    pub(crate) const REWRITES_UNCHANGED: u32 = 1 << 1;
    /// Every change is written at once.
    pub(crate) const NO_INTERVAL: u32 = 1 << 2;
    /// A failed write is tried again at once.
    pub(crate) const RETRIES_AT_ONCE: u32 = 1 << 3;
    /// A write asked for with [`Board::write_again`] that fails is
    /// forgotten.
    pub(crate) const OWED_FORGOTTEN: u32 = 1 << 4;
    /// Every post wakes the publisher, also while it waits for the end
    /// of an interval.
    pub(crate) const WOKEN_BY_EVERY_POST: u32 = 1 << 5;

    fn has(self, flag: u32) -> bool {
        self.0 & flag != 0
    }
}

/// The pace of the writes: at most one per interval, none while nothing
/// changes, and a change is never left unwritten.
#[derive(Debug, Clone)]
pub struct Pace {
    interval_ms: u64,
    written: Option<Counters>,
    tried_at: Option<u64>,
    mutants: Mutants,
}

impl Pace {
    /// A pace of at most one write in `interval_ms`.
    pub fn new(interval_ms: u64) -> Self {
        Self {
            interval_ms,
            written: None,
            tried_at: None,
            mutants: Mutants::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with(mut self, mutants: u32) -> Self {
        self.mutants = Mutants(mutants);
        self
    }

    /// When `current` is due, at the time `now`.
    pub fn due(&self, current: &Counters, now: u64) -> Due {
        let free_at = self.tried_at.map(|at| at.saturating_add(self.interval_ms));
        let free = self.mutants.has(Mutants::NO_INTERVAL) || free_at.is_none_or(|at| now >= at);
        if self.written.as_ref() == Some(current) {
            return match free_at {
                Some(at) if self.mutants.has(Mutants::REWRITES_UNCHANGED) && !free => Due::At(at),
                _ if self.mutants.has(Mutants::REWRITES_UNCHANGED) => Due::Now,
                _ => Due::Never,
            };
        }
        match free_at {
            _ if free => Due::Now,
            _ if self.mutants.has(Mutants::NEEDS_ANOTHER_CHANGE) => Due::Never,
            Some(at) => Due::At(at),
            None => Due::Now,
        }
    }

    /// When something that is not in the counters is due, at the time
    /// `now`: as for counters that changed.
    pub fn due_changed(&self, now: u64) -> Due {
        let free_at = self.tried_at.map(|at| at.saturating_add(self.interval_ms));
        match free_at {
            Some(at) if now < at => Due::At(at),
            _ => Due::Now,
        }
    }

    /// `counters` were written at `now`.
    pub fn wrote(&mut self, counters: Counters, now: u64) {
        self.written = Some(counters);
        self.tried_at = Some(now);
    }

    /// A write at `now` failed: the next is tried no sooner than an
    /// interval later.
    pub fn failed(&mut self, now: u64) {
        if !self.mutants.has(Mutants::RETRIES_AT_ONCE) {
            self.tried_at = Some(now);
        }
    }
}

#[derive(Debug, Default)]
struct Posted {
    counters: Counters,
    store: StoreShown,
    /// What is posted is to be written without waiting for the
    /// interval ([`Board::write_again`]).
    at_once: bool,
    stop: bool,
    /// How often [`Board::publish`] has tried to write the file, done
    /// or failed.
    attempts: u64,
    /// Whether [`Board::publish`] waits for a change and for nothing
    /// else: only then does a post wake it. While it waits for the end
    /// of an interval, the write at that end takes whatever is posted
    /// by then, so a post has nothing to wake it for. Woken by every
    /// post, it took most of its time in the wakes alone: with a post
    /// every 20 µs, 95 ms a second against 9 ms for its writes.
    awaits_change: bool,
    /// How often [`Board::publish`] has woken from a wait.
    wakes: u64,
    /// A defect, for tests: every post wakes [`Board::publish`].
    every_post_wakes: bool,
}

/// Where the queue thread puts its counters for the thread that writes
/// the file.
#[derive(Debug, Default)]
pub struct Board {
    posted: Mutex<Posted>,
    changed: Condvar,
    /// The last status the publishing thread made ([`Board::keep_latest`]),
    /// for the metrics endpoint ([`Board::latest`], M4.1). A lock of its
    /// own, which the queue's thread never takes: the endpoint reads it
    /// and takes no lock the I/O path takes.
    latest: Mutex<Option<Arc<Status>>>,
}

impl Board {
    /// An empty board.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Posted> {
        // The lock is held for a copy only: a panic while it is held
        // leaves whole counters.
        self.posted
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Put the counters up. Does no I/O and waits for none: the lock is
    /// never held across a write of the file. Wakes the publishing
    /// thread only if they changed and it waits for a change: while it
    /// waits for the end of an interval, the write at that end takes
    /// whatever is posted by then.
    pub fn post(&self, counters: Counters) {
        let mut posted = self.lock();
        if posted.counters != counters {
            posted.counters = counters;
            if posted.awaits_change || posted.every_post_wakes {
                self.changed.notify_all();
            }
        }
    }

    /// Put the store's and the pump's state up, as [`Board::post`] does
    /// the counters. The uploader's part is not the queue thread's: what
    /// [`Board::post_upload`] put up is kept, whatever `shown` holds.
    pub fn post_store(&self, mut shown: StoreShown) {
        let mut posted = self.lock();
        shown.upload = posted.store.upload;
        shown.channel = posted.store.channel;
        shown.encryption = posted.store.encryption;
        if posted.store != shown {
            posted.store = shown;
            if posted.awaits_change || posted.every_post_wakes {
                self.changed.notify_all();
            }
        }
    }

    /// Put the uploader's state up, from its own thread, as
    /// [`Board::post_store`] does the store's: a change of it is written
    /// as a change of the counters is.
    pub fn post_upload(&self, upload: UploadShown) {
        let mut posted = self.lock();
        if posted.store.upload != Some(upload) {
            posted.store.upload = Some(upload);
            if posted.awaits_change || posted.every_post_wakes {
                self.changed.notify_all();
            }
        }
    }

    /// Put the channel up, from its own thread or from serve, as
    /// [`Board::post_upload`] does the uploader's.
    pub fn post_channel(&self, channel: ChannelShown) {
        let mut posted = self.lock();
        if posted.store.channel != Some(channel) {
            posted.store.channel = Some(channel);
            if posted.awaits_change || posted.every_post_wakes {
                self.changed.notify_all();
            }
        }
    }

    /// Put the volume's encryption up (M4.5f, version 32), from serve at
    /// the start or from the uploader's thread, as [`Board::post_upload`]
    /// does the uploader's.
    pub fn post_encryption(&self, encryption: EncryptionShown) {
        let mut posted = self.lock();
        if posted.store.encryption != Some(encryption) {
            posted.store.encryption = Some(encryption);
            if posted.awaits_change || posted.every_post_wakes {
                self.changed.notify_all();
            }
        }
    }

    /// How often [`Board::publish`] has woken from a wait, and how
    /// often it has tried to write: for tests of what its wakes cost.
    pub fn wakes_and_attempts(&self) -> (u64, u64) {
        let posted = self.lock();
        (posted.wakes, posted.attempts)
    }

    /// For tests: whether [`Board::publish`] waits for a change and for
    /// nothing else. Read under the board's lock, so a waiting thread
    /// has let go of it in its wait.
    #[cfg(test)]
    pub(crate) fn awaits_change(&self) -> bool {
        self.lock().awaits_change
    }

    /// Wait until [`Board::publish`] has tried to write the file at
    /// least once, done or failed, for at most `limit`; whether it
    /// has. The daemon says `ready` after this: until the new
    /// instance's first write the file is the one the instance before
    /// left, and `status` would show that instance's pid and counters
    /// as the serving daemon's. A write that failed counts: writing the
    /// status holds nothing up.
    pub fn first_write_tried(&self, limit: Duration) -> bool {
        let until = Instant::now() + limit;
        let mut posted = self.lock();
        while posted.attempts == 0 {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            posted = self
                .changed
                .wait_timeout(posted, left)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        true
    }

    /// Have [`Board::publish`] write the file once more, at once, with
    /// what is posted: for a value the writer reads elsewhere and that
    /// has changed. Nothing posted is replaced. The write is owed until
    /// one succeeds: if it fails it is tried again an interval later,
    /// as a failed write of changed counters is, and at the stop if it
    /// is still owed then.
    pub fn write_again(&self) {
        self.lock().at_once = true;
        self.changed.notify_all();
    }

    /// Keep `status` as the last one made, from the thread that writes
    /// the file ([`Board::publish`]'s `write`), for [`Board::latest`]. The
    /// one kept before is replaced whole: a reader holds either.
    pub fn keep_latest(&self, status: Status) {
        let status = Arc::new(status);
        *self
            .latest
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(status);
    }

    /// The last status kept ([`Board::keep_latest`]); `None` before the
    /// first. Takes only its own lock, for the copy of a pointer: never
    /// the lock of what the queue's thread posts, so that a reader that
    /// stalls (a metrics scraper) holds up no request.
    pub fn latest(&self) -> Option<Arc<Status>> {
        self.latest
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Tell [`Board::publish`] to write what is posted and return.
    pub fn stop(&self) {
        self.lock().stop = true;
        self.changed.notify_all();
    }

    /// Write the posted counters whenever `pace` says so, with `write`,
    /// until [`Board::stop`]; then write the last ones if they were not
    /// written, and return how many writes failed. `write` is given the
    /// counters and the number of failures so far.
    pub fn publish(
        &self,
        pace: Pace,
        mut write: impl FnMut(&Counters, u64) -> io::Result<()>,
    ) -> u64 {
        self.publish_with_store(pace, |counters, _, failures| write(counters, failures))
    }

    /// [`Board::publish`] for a `write` that is also given the store's
    /// state as posted ([`Board::post_store`]). A change of it is
    /// written as a change of the counters is.
    pub fn publish_with_store(
        &self,
        mut pace: Pace,
        mut write: impl FnMut(&Counters, &StoreShown, u64) -> io::Result<()>,
    ) -> u64 {
        let started = Instant::now();
        let now = || u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let mut failures = 0u64;
        let mut written_store = StoreShown::default();
        // A write that was asked for at once and has not succeeded
        // yet. Neither the counters nor the store's state say that it
        // is owed: both may equal what was written last.
        let mut owed = false;
        let mut posted = self.lock();
        posted.every_post_wakes = pace.mutants.has(Mutants::WOKEN_BY_EVERY_POST);
        loop {
            let mut due = pace.due(&posted.counters, now());
            if due == Due::Never && (posted.store != written_store || owed) {
                due = pace.due_changed(now());
            }
            let last = posted.stop;
            if posted.at_once || matches!(due, Due::Now) || (last && due != Due::Never) {
                let (counters, store) = (posted.counters, posted.store);
                owed |= posted.at_once && !pace.mutants.has(Mutants::OWED_FORGOTTEN);
                posted.at_once = false;
                drop(posted);
                let written = write(&counters, &store, failures);
                posted = self.lock();
                posted.attempts += 1;
                self.changed.notify_all();
                match written {
                    Ok(()) => {
                        owed = false;
                        written_store = store;
                        pace.wrote(counters, now());
                    }
                    Err(_) => {
                        failures += 1;
                        pace.failed(now());
                        if last {
                            return failures;
                        }
                    }
                }
                continue;
            }
            if last {
                return failures;
            }
            posted = match due {
                Due::At(at) => {
                    let wait = Duration::from_millis(at.saturating_sub(now()).max(1));
                    let (guard, _) = self
                        .changed
                        .wait_timeout(posted, wait)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard
                }
                _ => {
                    posted.awaits_change = true;
                    let mut guard = self
                        .changed
                        .wait(posted)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.awaits_change = false;
                    guard
                }
            };
            posted.wakes += 1;
        }
    }
}

/// What every message about a failed or refused volume says of a pool
/// that is imported on its device, and `status` with it. The daemon
/// does not act on a pool: it is below ZFS, the device is gone, and it
/// knows no pool. It says the state and the step; making the pool read
/// is the operator's, and later the agent's.
///
/// What it says was measured by the testing session on the daemon
/// (runs 43093721420, 43100887191, 43100211375) and read in OpenZFS
/// 2.4.1 (`zio_done`): after the device is gone the pool's writes fail
/// at once, and ZFS executes a failed allocating write again without
/// end instead of suspending, so the pool reads ONLINE with one
/// transaction group syncing for ever; with a log device, synchronous
/// writes were still acknowledged minutes later. The first read that
/// had to reach the device suspended the pool within a second or two
/// (a read of an uncached file, the start of a scrub). It does not
/// say "export the pool": what an export does in that state is not
/// measured. (That a pool is exported before its volume is detached
/// is said where `detach` is described: that is about before.)
pub const POOL_WARNING: &str = "a pool imported on this volume's device does not notice that \
     the device is gone while it only writes: it goes on reading ONLINE and, with a log \
     device, acknowledging synchronous writes that never reach the volume. A read that must \
     reach the device suspends it (for example `zpool scrub POOL`), and the pool cannot be \
     imported again before a reboot";

/// The volume's failure note, as `status` found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Noted {
    /// There is none.
    Nothing,
    /// One is there and is not a whole record: it counts as a failure
    /// while a client held the device.
    Unreadable,
    /// One is there. It counts if it is of this boot.
    Whole(StoredFailure),
}

/// What `status` prints of a `cache` volume's part, in the order of
/// [`cache_fields`].
const CACHE_KEYS: [&str; CACHE_FIELDS] = [
    "cache_volume",
    "cache_bound",
    "cache_dirty_data_max",
    "cache_floor",
    "cache_under_floor",
    "cache_used_image",
    "cache_used_copies",
    "cache_used_state",
    "cache_evictable",
    "cache_overshoot",
    "cache_overshoot_max",
    "cache_past_bound",
    "cache_hold",
    "cache_writes_held",
    "cache_writes_held_max",
    "cache_held_oldest_ms",
    "cache_fs_free",
    "cache_reserve",
    "cache_present_blocks",
    "cache_slots_used",
    "cache_fetches",
    "cache_filled",
    "cache_reads_waited",
    "cache_reads_waiting",
    "cache_evicted",
    "cache_passes",
    "cache_scrub",
    "cache_passed",
    "cache_scrub_expired",
    "cache_hydrate",
    "cache_hydrate_hold",
    "cache_hydrate_rate",
    "cache_hydrated",
    "cache_hydrate_total",
    "cache_hydrate_fetched",
    "cache_hydrate_filled",
    "cache_enospc_passed",
    "cache_enospc_reads",
    "cache_enospc_channel_reads",
    "cache_held_longest_ms",
    "cache_fetching_bytes",
    "cache_fetching_bytes_max",
];

/// What `status` prints: keys and values, in order.
///
/// `pid` is there while the kernel shows a live server for this
/// volume's device: the process that wrote the file.
///
/// `cuts` is the count of cuts the serving daemon's store has made
/// (design §5.2) and `cut_group` the newest one's transaction group,
/// from a file of the eleventh version or later. `cut_opens`, from the
/// twelfth, says whether that cut opens as itself: `itself` if an import
/// of the volume at its instant, with no rewind, opens its pool state,
/// `rewind` if it opens only with a rewind to its group (after a rewind
/// import, until the pool's groups pass the abandoned ones). The count
/// is the daemon's own: it starts at 0 with each daemon, unless the
/// store holds cuts and took their state up, when it counts on from the
/// state's. A pool made on a partition of the
/// volume, not on the whole device, makes no cuts: its uberblocks are
/// not where the store looks for them.
///
/// A failure note of this boot decides the state, and is printed after
/// everything else: its boot, whether a client held the device, why,
/// and how long ago; then what became of the volume's device
/// (`failure_device`: none under the recorded number, or which and in
/// what state, and what removes it) and [`POOL_WARNING`]
/// (`failure_pool`). All of it comes from the notes and the driver, so
/// it is the same with no daemon running: this is where an operator
/// reads a failure or a refused start after the daemon has exited. A
/// note of another boot is not shown.
///
/// `located` is the device under the volume's recorded number
/// ([`lifecycle::locate`](crate::lifecycle::locate)), `status` the
/// file's content, `boot` this boot and `uptime_ms` the time now. The
/// counters of a file from another boot are not shown. The counters are
/// marked as left by a daemon that is gone when the kernel shows no
/// live server for this volume's device.
pub fn report(
    located: Option<&Located>,
    status: Option<&Status>,
    noted: Noted,
    boot: &[u8; 16],
    uptime_ms: u64,
) -> Vec<(&'static str, String)> {
    let ours = located.filter(|l| l.whose == Whose::Ours);
    let failure = match noted {
        Noted::Whole(stored) if stored.boot == *boot => Some(Some(stored)),
        Noted::Unreadable => Some(None),
        _ => None,
    };
    let state = match (located, ours) {
        _ if failure.is_some_and(|f| f.is_none_or(|f| f.failure.held == Held::Yes)) => {
            "failed, held by a client: not served again in this boot".to_string()
        }
        _ if failure.is_some_and(|f| f.is_some_and(|f| f.failure.held == Held::Unknown)) => {
            "failed, not known whether a client holds it: the next serve finds out".to_string()
        }
        _ if failure.is_some() => "failed: needs --acknowledge-failure".to_string(),
        (None, _) => "detached".to_string(),
        (Some(l), None) if l.whose == Whose::Unsure => format!(
            "unknown: device {} has this volume's values and no note",
            l.number
        ),
        (Some(l), None) => format!(
            "detached: device {} under the recorded number is not this volume's",
            l.number
        ),
        (_, Some(l)) => match l.state {
            DeviceState::Live => "serving",
            DeviceState::Waiting => "waiting for a server",
            DeviceState::Dead => "dead: never started, or deleted and still held",
        }
        .to_string(),
    };
    let mut lines = vec![("state", state)];
    if let Some(l) = ours {
        lines.push(("device", format!("/dev/ublkb{}", l.number)));
    }
    let status = status.filter(|s| s.boot == *boot);
    let shape = ours
        .map(|l| (l.shape.queues, l.shape.depth))
        .or(status.map(|s| (s.queues, s.depth)));
    if let Some((queues, depth)) = shape {
        lines.push(("queues", queues.to_string()));
        lines.push(("depth", depth.to_string()));
    }
    if let Some(s) = status {
        let c = &s.counters;
        for (key, value) in [
            ("reads", c.reads),
            ("writes", c.writes),
            ("flushes", c.flushes),
            ("discards", c.discards),
            ("write_zeroes", c.write_zeroes),
            ("refused", c.refused),
            ("held", c.in_flight),
        ] {
            lines.push((key, value.to_string()));
        }
        // The most held at once: only from a file that holds it.
        if s.version >= 28 {
            lines.push(("held_max", c.in_flight_max.to_string()));
        }
        // The bytes PUT (M4.1): only from a file that holds them, every
        // key whether or not the daemon uploads.
        if let Some(bytes) = s.shown.upload.and_then(|upload| upload.bytes) {
            for (key, value) in PUT_BYTES_KEYS.iter().zip(put_bytes_shown(&bytes)) {
                lines.push((key, value.to_string()));
            }
        }
        // The commands the driver ended otherwise than OK: only from a
        // file that holds them, so that a file of an older version
        // shows no count it did not keep.
        if s.version >= 10 {
            lines.push(("commands_aborted", c.commands_aborted.to_string()));
            lines.push(("commands_failed", c.commands_failed.to_string()));
            if c.commands_failed > 0 {
                lines.push(("last_command_failure", c.last_command_failure.to_string()));
            }
        }
        // Whether a stop was forced: only from a file that holds it.
        if s.version >= 22 {
            lines.push(("stop_forced", u64::from(c.stop_left > 0).to_string()));
            lines.push(("stop_left", c.stop_left.to_string()));
        }
        for (key, value) in [
            ("first_write_copies", s.first_write_copies),
            ("status_write_failures", s.failures),
            ("age_ms", uptime_ms.saturating_sub(s.written_ms)),
            ("status_version", u64::from(s.version)),
            ("start_ms", s.start_ms),
        ] {
            lines.push((key, value.to_string()));
        }
        let shown = &s.shown;
        if let Some(said) = shown.zeroes.said() {
            lines.push(("zeroes_applied", said.to_string()));
        }
        // The count of cuts and the newest cut's group, from a file
        // that holds them; `cut_group` once there is a cut, and
        // `cut_opens` with it from a file that says it.
        if let Some(cuts) = shown.cuts {
            lines.push(("cuts", cuts.count.to_string()));
            if let Some(newest) = cuts.newest {
                lines.push(("cut_group", newest.group.to_string()));
                if s.version >= 12 {
                    let opens = if newest.itself { "itself" } else { "rewind" };
                    lines.push(("cut_opens", opens.to_string()));
                }
            }
        }
        for (key, value) in PUMP_KEYS.iter().zip(pump_fields(&shown.pump)) {
            lines.push((key, value.to_string()));
        }
        // The store's I/O threads' queue, where there are threads.
        if let Some(q) = shown.io_queue.filter(|q| q.threads > 0) {
            for (key, value) in [
                ("io_threads", q.threads),
                ("io_in_flight", q.in_flight),
                ("io_waiting", q.waiting),
                ("io_waited", q.waited),
                ("io_in_flight_max", q.in_flight_max),
                ("io_waiting_max", q.waiting_max),
            ] {
                lines.push((key, value.to_string()));
            }
        }
        // The held cuts, from a file that has them, after the I/O
        // threads: every key, so that a reader finds them whether or not
        // the store holds cuts.
        if let Some(held) = shown.held {
            lines.push(("cut_state", held.state.said().to_string()));
            for (key, value) in [
                ("cuts_held", held.held),
                ("cut_copied_bytes", held.copied),
                ("cut_bound_bytes", held.bound),
                ("cuts_abandoned", held.abandoned),
            ] {
                lines.push((key, value.to_string()));
            }
            if let Some(replaced) = held.replaced {
                lines.push(("cuts_replaced", replaced.to_string()));
            }
            // From a file of the seventeenth version on (M2.4e).
            if let Some(holes) = held.holes {
                lines.push(("cut_holes", holes.state.said().to_string()));
                lines.push(("cut_hole_chunks", holes.chunks.to_string()));
            }
        }
        // The discards, from a file of the thirtieth version on (M4.2),
        // after the held cuts.
        if let Some(discards) = shown.discards {
            for (key, value) in [
                ("discard_ops", discards.ops),
                ("discard_blocks", discards.blocks),
                ("discard_start_whole", discards.start_whole),
            ] {
                lines.push((key, value.to_string()));
            }
        }
        // The imports that went back, from a file of the thirty-third
        // version on, after the discards.
        if let Some(imports) = shown.imports {
            for (key, value) in imports.fields() {
                lines.push((key, value.to_string()));
            }
        }
        // The intent map, from a file that has it, after the held cuts:
        // every key, as for them.
        if let Some(intent) = shown.intent {
            lines.push(("intent_state", intent.state.said().to_string()));
            for (key, value) in [
                ("intent_region_bytes", intent.region_bytes),
                ("intent_regions", intent.regions),
                ("intent_named", intent.named),
                ("intent_named_at_start", intent.named_at_start),
                ("intent_syncs", intent.syncs.count),
                ("intent_sync_ns", intent.syncs.sum_ns),
                ("intent_sync_max_ns", intent.syncs.max_ns),
                ("intent_waits", intent.waits),
            ] {
                lines.push((key, value.to_string()));
            }
            // From a file of the sixteenth version on (M2.4d).
            if let Some(header) = intent.header {
                let on = if header.on { "on" } else { "off" };
                lines.push(("intent_header_sync", on.to_string()));
                for (key, value) in [
                    ("intent_header_syncs", header.syncs.count),
                    ("intent_header_sync_ns", header.syncs.sum_ns),
                    ("intent_header_sync_max_ns", header.syncs.max_ns),
                ] {
                    lines.push((key, value.to_string()));
                }
            }
        }
        // The uploader, from a file that has it, after the intent map:
        // every key, whether or not the daemon uploads.
        if let Some(upload) = shown.upload {
            let text = |text: Text| {
                let said = text.said();
                if said.is_empty() {
                    "none".to_string()
                } else {
                    said
                }
            };
            lines.push(("upload", upload.said()));
            lines.push(("upload_state", upload.state.said().to_string()));
            lines.push(("upload_cut", upload.cut.to_string()));
            lines.push(("upload_wait_ms", upload.wait_ms.to_string()));
            lines.push(("upload_why", text(upload.why)));
            lines.push(("lease", upload.lease.said().to_string()));
            lines.push(("lease_holder", text(upload.holder)));
            lines.push(("lease_epoch", upload.epoch.to_string()));
            lines.push(("lease_expires_unix_ms", upload.expires_unix_ms.to_string()));
            let f = &upload.figures;
            for (key, value) in [
                ("uploaded", f.uploaded),
                ("uploaded_whole", f.uploaded_whole),
                ("upload_blocks", f.blocks),
                ("upload_found_committed", f.found_committed),
                ("upload_committed_gone", f.not_held),
                ("upload_committed_named", f.named),
                ("upload_committed_kept", f.kept),
                ("upload_mismatches", f.mismatches),
                ("upload_abandoned_at_mismatch", f.abandoned_at_mismatch),
                ("upload_cuts_lost", f.lost),
                ("upload_given_up", f.gave_up),
                ("upload_errors", f.errors),
            ] {
                lines.push((key, value.to_string()));
            }
            // From a file of the seventeenth version on (M2.4e).
            if let Some(zero_blocks) = f.zero_blocks {
                lines.push(("upload_zero_blocks", zero_blocks.to_string()));
            }
            // From a file of the thirtieth version on (M4.2).
            if let (Some(saved), Some(holes)) = (f.discard_saved_blocks, f.discard_holes) {
                lines.push(("upload_discard_saved_blocks", saved.to_string()));
                lines.push(("upload_discard_holes", holes.to_string()));
            }
            lines.push(("upload_checked", upload.checked.said().to_string()));
            lines.push(("upload_rule", upload.rule.said().to_string()));
            lines.push(("upload_last_error", text(upload.last_error)));
            // From a file of the eighteenth version on (M2.5-2).
            if let Some(not_offered) = f.not_offered {
                lines.push(("upload_not_offered", not_offered.to_string()));
            }
            // From a file of the nineteenth version on (M2.4f).
            if let Some(lost_whole) = f.lost_whole {
                lines.push(("upload_cuts_lost_whole", lost_whole.to_string()));
            }
            // From a file of the twenty-third version on (M3.1c).
            if let Some(advanced) = f.bases_advanced {
                lines.push(("upload_bases_advanced", advanced.to_string()));
            }
            if let Some(eviction) = f.eviction {
                lines.push(("upload_eviction", eviction.said().to_string()));
            }
            if let Some(p) = upload.publish {
                for (key, value) in [
                    ("publish_accepted", p.accepted),
                    ("publish_published", p.published),
                    ("publish_found", p.found),
                    ("publish_refused", p.refused),
                    ("publish_expired", p.expired),
                    ("publish_withdrawn", p.withdrawn),
                    ("publish_pending", p.pending),
                ] {
                    lines.push((key, value.to_string()));
                }
                lines.push(("publish_oldest", text(p.oldest)));
                lines.push(("publish_oldest_ms", p.oldest_ms.to_string()));
                lines.push(("publish_last", text(p.last)));
                lines.push(("publish_last_cut", p.last_cut.to_string()));
                lines.push(("publish_last_group", p.last_group.to_string()));
                // From a file of the twentieth version on (M2.7b-2).
                if let Some(r) = p.retires {
                    lines.push(("publish_retired", r.retired.to_string()));
                    lines.push(("publish_retire_gone", r.gone.to_string()));
                    lines.push(("publish_retire_other", r.other.to_string()));
                }
            }
            // From a file of the thirty-first version on (M4.4).
            if let Some(sweeps) = upload.sweeps {
                for (i, key) in SWEEP_KEYS.iter().enumerate() {
                    let said = match sweeps.value(i) {
                        Value::Coded(_, word) => word.to_string(),
                        Value::Number(n) => n.to_string(),
                        _ => String::new(),
                    };
                    lines.push((key, said));
                }
            }
        }
        // The channel, from a file that has it: every key, whether or not
        // the daemon has one.
        if let Some(channel) = shown.channel {
            lines.push(("control", channel.state.said().to_string()));
            lines.push(("control_answered", channel.answered.to_string()));
            lines.push(("control_peer", channel.peer.to_string()));
            lines.push(("control_malformed", channel.malformed.to_string()));
            // From a file of the twenty-first version on.
            if let Some(hung_up) = channel.hung_up {
                lines.push(("control_hung_up", hung_up.to_string()));
            }
        }
        // A `cache` volume's part, from a file of the twenty-fourth
        // version on (M3.8; the chunks evicted and the passes from the
        // twenty-fifth, 0 for the twenty-fourth; the scrub, the
        // blocks passed through and the expiries from the
        // twenty-sixth, 0 before; hydration's from the twenty-seventh,
        // `idle`, `none` and 0 before; the ENOSPC pass-through's counts
        // and G2's figures from the twenty-eighth, 0 before): every key,
        // whatever the volume, and
        // the bytes of the regions written since the last cut on a `cache`
        // volume.
        if let Some(cache) = shown.cache {
            let fields = cache_fields(&cache);
            for (i, key) in CACHE_KEYS.iter().enumerate() {
                let said = match *key {
                    "cache_hold" => cache.hold.said().to_string(),
                    "cache_hydrate" => cache.hydrate.said().to_string(),
                    "cache_hydrate_hold" => cache.hydrate_hold.said().to_string(),
                    _ => fields[i].to_string(),
                };
                lines.push((key, said));
            }
            if cache.volume {
                let since_cut = shown
                    .intent
                    .map_or(0, |intent| intent.named.saturating_mul(intent.region_bytes));
                lines.push(("cache_since_cut", since_cut.to_string()));
            }
        }
        // The volume's encryption, from a file of the thirty-second
        // version on (M4.5f): every key, 0 on a plain volume.
        if let Some(encryption) = shown.encryption {
            for (key, value) in ENCRYPTION_KEYS.iter().zip(encryption.fields) {
                lines.push((key, value.to_string()));
            }
        }
        let live = ours.is_some_and(|l| l.state == DeviceState::Live);
        if live {
            lines.push(("pid", s.pid.to_string()));
        }
        let counters = if live {
            format!("of the serving daemon, pid {}", s.pid)
        } else {
            format!("left by a daemon that is gone, pid {}", s.pid)
        };
        lines.push(("counters", counters));
    }
    match failure {
        None => {}
        Some(None) => lines.push(("failure", "the failure note cannot be read".to_string())),
        Some(Some(stored)) => {
            let boot: String = stored.boot.iter().map(|b| format!("{b:02x}")).collect();
            let held = match stored.failure.held {
                Held::Yes => "yes",
                Held::No => "no",
                Held::Unknown => "unknown",
            };
            lines.push(("failure", stored.failure.reason.to_string()));
            lines.push(("failure_held", held.to_string()));
            lines.push(("failure_boot", boot));
            lines.push((
                "failure_age_ms",
                uptime_ms.saturating_sub(stored.written_ms).to_string(),
            ));
        }
    }
    if failure.is_some() {
        let device = match located {
            None => "none under the volume's recorded number: deleted, or never there".to_string(),
            Some(l) if l.whose == Whose::Ours => format!(
                "/dev/ublkb{} is this volume's and {}",
                l.number,
                match l.state {
                    DeviceState::Live => "live: it has a server",
                    DeviceState::Waiting =>
                        "waits for a server it will not get: the next serve or a detach \
                         deletes it",
                    DeviceState::Dead =>
                        "deleted, and something still holds it: its number is free when \
                         that lets go",
                }
            ),
            // The words of a refused start, for the same device.
            Some(l) if l.whose == Whose::Unsure => crate::lifecycle::unnoted(l.number, l.state),
            Some(l) => format!(
                "device {} under the recorded number is not this volume's",
                l.number
            ),
        };
        lines.push(("failure_device", device));
        lines.push(("failure_pool", POOL_WARNING.to_string()));
    }
    lines
}

/// What a status key is, for the metrics endpoint (M4.1 part B;
/// `docs/skyzfs-m4-metrics-plan.md` §3). [`KINDS`] says it for every key
/// [`keys`] gives, and a test holds the two together, so that no key can be
/// added without saying.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Only rises while this daemon serves: `skyzfs_<key>_total`.
    Counter,
    /// A value now, a most or a setting: `skyzfs_<key>`.
    Gauge,
    /// A code with a word for each value: `skyzfs_<key>` with the code,
    /// and `skyzfs_<key>_info{value="<word>"} 1`.
    Enumeration,
    /// A text: not a value, and not exposed.
    Text,
}

/// A status key's value, as [`keys`] gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A number.
    Number(u64),
    /// A signed number (`last_command_failure`, a negated error number).
    Signed(i64),
    /// A code and its word, as `status` prints it (`unsaid` for a code
    /// this version does not know, `u64::MAX`).
    Coded(u64, &'static str),
    /// A text.
    Text(String),
}

/// Every key of [`keys`], and what it is. The keys are `status`'s where it
/// prints one, and the module docs' table names each.
pub const KINDS: &[(&str, Kind)] = &[
    ("status_version", Kind::Gauge),
    ("pid", Kind::Gauge),
    ("queues", Kind::Gauge),
    ("depth", Kind::Gauge),
    ("boot", Kind::Text),
    ("identity", Kind::Text),
    ("written_ms", Kind::Gauge),
    ("reads", Kind::Counter),
    ("writes", Kind::Counter),
    ("flushes", Kind::Counter),
    ("discards", Kind::Counter),
    ("write_zeroes", Kind::Counter),
    ("refused", Kind::Counter),
    ("held", Kind::Gauge),
    ("held_max", Kind::Gauge),
    ("put_bytes_segment", Kind::Counter),
    ("put_bytes_node", Kind::Counter),
    ("put_bytes_commit", Kind::Counter),
    ("put_bytes_refs", Kind::Counter),
    ("put_bytes_other", Kind::Counter),
    ("committed_bytes_segment", Kind::Counter),
    ("committed_bytes_node", Kind::Counter),
    ("committed_bytes_commit", Kind::Counter),
    ("committed_bytes_refs", Kind::Counter),
    ("committed_bytes_other", Kind::Counter),
    ("lost_resent_bytes", Kind::Counter),
    ("lost_cut_bytes", Kind::Counter),
    ("abandoned_bytes", Kind::Counter),
    ("not_a_cut_lease_bytes", Kind::Counter),
    ("not_a_cut_publish_bytes", Kind::Counter),
    ("put_bytes_sdk_extra_cut", Kind::Counter),
    ("put_bytes_sdk_extra_not_a_cut", Kind::Counter),
    ("put_sdk_interceptor", Kind::Gauge),
    ("last_cut", Kind::Gauge),
    ("last_cut_bytes_segment", Kind::Gauge),
    ("last_cut_bytes_node", Kind::Gauge),
    ("last_cut_bytes_commit", Kind::Gauge),
    ("last_cut_bytes_refs", Kind::Gauge),
    ("last_cut_bytes_other", Kind::Gauge),
    ("commands_aborted", Kind::Counter),
    ("commands_failed", Kind::Counter),
    ("last_command_failure", Kind::Gauge),
    ("stop_left", Kind::Gauge),
    ("first_write_copies", Kind::Counter),
    ("status_write_failures", Kind::Counter),
    ("start_ms", Kind::Gauge),
    ("zeroes_applied", Kind::Enumeration),
    ("cuts", Kind::Counter),
    ("cut_group", Kind::Gauge),
    ("cut_opens", Kind::Enumeration),
    ("pump_submit_count", Kind::Counter),
    ("pump_submit_ns", Kind::Counter),
    ("pump_submit_max_ns", Kind::Gauge),
    ("pump_commit_read_count", Kind::Counter),
    ("pump_commit_read_ns", Kind::Counter),
    ("pump_commit_read_max_ns", Kind::Gauge),
    ("pump_commit_other_count", Kind::Counter),
    ("pump_commit_other_ns", Kind::Counter),
    ("pump_commit_other_max_ns", Kind::Gauge),
    ("io_threads", Kind::Gauge),
    ("io_in_flight", Kind::Gauge),
    ("io_waiting", Kind::Gauge),
    ("io_waited", Kind::Counter),
    ("io_in_flight_max", Kind::Gauge),
    ("io_waiting_max", Kind::Gauge),
    ("cut_state", Kind::Enumeration),
    ("cuts_held", Kind::Gauge),
    ("cut_copied_bytes", Kind::Gauge),
    ("cut_bound_bytes", Kind::Gauge),
    ("cuts_abandoned", Kind::Counter),
    ("cuts_replaced", Kind::Counter),
    ("cut_holes", Kind::Enumeration),
    ("cut_hole_chunks", Kind::Gauge),
    ("discard_ops", Kind::Counter),
    ("discard_blocks", Kind::Counter),
    ("discard_start_whole", Kind::Counter),
    ("cut_back_older", Kind::Counter),
    ("cut_back_other", Kind::Counter),
    ("cut_back_unseen", Kind::Counter),
    ("cut_back_checkpoint", Kind::Counter),
    ("intent_state", Kind::Enumeration),
    ("intent_region_bytes", Kind::Gauge),
    ("intent_regions", Kind::Gauge),
    ("intent_named", Kind::Gauge),
    ("intent_named_at_start", Kind::Gauge),
    ("intent_syncs", Kind::Counter),
    ("intent_sync_ns", Kind::Counter),
    ("intent_sync_max_ns", Kind::Gauge),
    ("intent_waits", Kind::Counter),
    ("intent_header_sync", Kind::Enumeration),
    ("intent_header_syncs", Kind::Counter),
    ("intent_header_sync_ns", Kind::Counter),
    ("intent_header_sync_max_ns", Kind::Gauge),
    ("upload_state", Kind::Enumeration),
    ("upload_cut", Kind::Gauge),
    ("upload_wait_ms", Kind::Gauge),
    ("upload_why", Kind::Text),
    ("lease", Kind::Enumeration),
    ("lease_holder", Kind::Text),
    ("lease_epoch", Kind::Gauge),
    ("lease_expires_unix_ms", Kind::Gauge),
    ("uploaded", Kind::Counter),
    ("uploaded_whole", Kind::Counter),
    ("upload_blocks", Kind::Counter),
    ("upload_found_committed", Kind::Counter),
    ("upload_committed_gone", Kind::Counter),
    ("upload_committed_named", Kind::Counter),
    ("upload_committed_kept", Kind::Counter),
    ("upload_mismatches", Kind::Counter),
    ("upload_abandoned_at_mismatch", Kind::Counter),
    ("upload_cuts_lost", Kind::Counter),
    ("upload_given_up", Kind::Counter),
    ("upload_errors", Kind::Counter),
    ("upload_zero_blocks", Kind::Counter),
    ("upload_discard_saved_blocks", Kind::Counter),
    ("upload_discard_holes", Kind::Counter),
    ("upload_checked", Kind::Enumeration),
    ("upload_rule", Kind::Enumeration),
    ("upload_last_error", Kind::Text),
    ("upload_not_offered", Kind::Counter),
    ("upload_cuts_lost_whole", Kind::Counter),
    ("upload_bases_advanced", Kind::Counter),
    ("upload_eviction", Kind::Enumeration),
    ("publish_accepted", Kind::Counter),
    ("publish_published", Kind::Counter),
    ("publish_found", Kind::Counter),
    ("publish_refused", Kind::Counter),
    ("publish_expired", Kind::Counter),
    ("publish_withdrawn", Kind::Counter),
    ("publish_pending", Kind::Gauge),
    ("publish_oldest", Kind::Text),
    ("publish_oldest_ms", Kind::Gauge),
    ("publish_last", Kind::Text),
    ("publish_last_cut", Kind::Gauge),
    ("publish_last_group", Kind::Gauge),
    ("publish_retired", Kind::Counter),
    ("publish_retire_gone", Kind::Counter),
    ("publish_retire_other", Kind::Counter),
    ("sweep_sweeping", Kind::Gauge),
    ("sweeps", Kind::Counter),
    ("sweeps_done", Kind::Counter),
    ("sweeps_given_up", Kind::Counter),
    ("sweeps_refused", Kind::Counter),
    ("sweeps_failed", Kind::Counter),
    ("sweeps_given_up_in_a_row", Kind::Gauge),
    ("sweep_deleted", Kind::Counter),
    ("sweep_deleted_bytes", Kind::Counter),
    ("sweep_longest_ms", Kind::Gauge),
    ("sweep_retired_since", Kind::Gauge),
    ("sweep_asked", Kind::Gauge),
    ("sweep_last_began_unix_ms", Kind::Gauge),
    ("sweep_last_why", Kind::Enumeration),
    ("sweep_last_ended", Kind::Enumeration),
    ("sweep_last_reference_ms", Kind::Gauge),
    ("sweep_last_mark_ms", Kind::Gauge),
    ("sweep_last_took_ms", Kind::Gauge),
    ("sweep_last_roots", Kind::Gauge),
    ("sweep_last_young", Kind::Gauge),
    ("sweep_last_gets", Kind::Gauge),
    ("sweep_last_deleted_manifest", Kind::Gauge),
    ("sweep_last_deleted_commit", Kind::Gauge),
    ("sweep_last_deleted_node", Kind::Gauge),
    ("sweep_last_deleted_seg", Kind::Gauge),
    ("sweep_last_deleted_bytes_manifest", Kind::Gauge),
    ("sweep_last_deleted_bytes_commit", Kind::Gauge),
    ("sweep_last_deleted_bytes_node", Kind::Gauge),
    ("sweep_last_deleted_bytes_seg", Kind::Gauge),
    ("sweep_last_given_up", Kind::Gauge),
    ("sweep_last_live_slice_bytes", Kind::Gauge),
    ("sweep_last_dead_slice_bytes", Kind::Gauge),
    ("sweep_last_segment_bytes", Kind::Gauge),
    ("sweep_last_unsized_segments", Kind::Gauge),
    ("sweep_last_stray", Kind::Gauge),
    ("control", Kind::Enumeration),
    ("control_answered", Kind::Counter),
    ("control_peer", Kind::Counter),
    ("control_malformed", Kind::Counter),
    ("control_hung_up", Kind::Counter),
    ("cache_volume", Kind::Gauge),
    ("cache_bound", Kind::Gauge),
    ("cache_dirty_data_max", Kind::Gauge),
    ("cache_floor", Kind::Gauge),
    ("cache_under_floor", Kind::Gauge),
    ("cache_used_image", Kind::Gauge),
    ("cache_used_copies", Kind::Gauge),
    ("cache_used_state", Kind::Gauge),
    ("cache_evictable", Kind::Gauge),
    ("cache_overshoot", Kind::Gauge),
    ("cache_overshoot_max", Kind::Gauge),
    ("cache_past_bound", Kind::Counter),
    ("cache_hold", Kind::Enumeration),
    ("cache_writes_held", Kind::Gauge),
    ("cache_writes_held_max", Kind::Gauge),
    ("cache_held_oldest_ms", Kind::Gauge),
    ("cache_fs_free", Kind::Gauge),
    ("cache_reserve", Kind::Gauge),
    ("cache_present_blocks", Kind::Gauge),
    ("cache_slots_used", Kind::Gauge),
    ("cache_fetches", Kind::Counter),
    ("cache_filled", Kind::Counter),
    ("cache_reads_waited", Kind::Counter),
    ("cache_reads_waiting", Kind::Gauge),
    ("cache_evicted", Kind::Counter),
    ("cache_passes", Kind::Counter),
    ("cache_scrub", Kind::Gauge),
    ("cache_passed", Kind::Counter),
    ("cache_scrub_expired", Kind::Counter),
    ("cache_hydrate", Kind::Enumeration),
    ("cache_hydrate_hold", Kind::Enumeration),
    ("cache_hydrate_rate", Kind::Gauge),
    ("cache_hydrated", Kind::Gauge),
    ("cache_hydrate_total", Kind::Gauge),
    ("cache_hydrate_fetched", Kind::Counter),
    ("cache_hydrate_filled", Kind::Counter),
    ("cache_enospc_passed", Kind::Counter),
    ("cache_enospc_reads", Kind::Counter),
    ("cache_enospc_channel_reads", Kind::Counter),
    ("cache_held_longest_ms", Kind::Gauge),
    ("cache_fetching_bytes", Kind::Gauge),
    ("cache_fetching_bytes_max", Kind::Gauge),
    ("encryption", Kind::Gauge),
    ("key_id", Kind::Gauge),
    ("put_bytes_crypto", Kind::Counter),
    ("auth_failures_frame", Kind::Counter),
    ("auth_failures_object", Kind::Counter),
    ("auth_failures_superblock", Kind::Counter),
    ("auth_failures_hash", Kind::Counter),
    ("refs_seq_high", Kind::Gauge),
    ("refs_seq_mark", Kind::Gauge),
    ("refs_replay_refusals_seq", Kind::Counter),
    ("refs_replay_refusals_body", Kind::Counter),
    ("refs_replay_refusals_head", Kind::Counter),
    ("refs_replay_refusals_rows", Kind::Counter),
    ("refs_refused", Kind::Gauge),
    ("sb_generation", Kind::Gauge),
    ("sb_refused", Kind::Gauge),
    ("kdf_unlocked", Kind::Gauge),
    ("segment_id_reused", Kind::Counter),
    ("refs_walk_missing", Kind::Counter),
    ("accept_refs_refused", Kind::Counter),
];

/// What [`KINDS`] says of `key`; `None` for a key it does not name.
pub fn kind_of(key: &str) -> Option<Kind> {
    KINDS.iter().find(|(k, _)| *k == key).map(|(_, kind)| *kind)
}

/// The bytes PUT (M4.1), by status key: the plan's metric (without
/// `skyzfs_` and `_total`) and its label (§3, "The new keys"). Every other
/// key is its own metric with no label but the volume.
/// A status key, its metric and its label besides the volume.
type Metric = (
    &'static str,
    &'static str,
    Option<(&'static str, &'static str)>,
);

const PUT_BYTES_METRICS: [Metric; PUT_BYTES_SHOWN] = [
    ("put_bytes_segment", "put_bytes", Some(("kind", "segment"))),
    ("put_bytes_node", "put_bytes", Some(("kind", "node"))),
    ("put_bytes_commit", "put_bytes", Some(("kind", "commit"))),
    ("put_bytes_refs", "put_bytes", Some(("kind", "refs"))),
    ("put_bytes_other", "put_bytes", Some(("kind", "other"))),
    (
        "committed_bytes_segment",
        "committed_bytes",
        Some(("kind", "segment")),
    ),
    (
        "committed_bytes_node",
        "committed_bytes",
        Some(("kind", "node")),
    ),
    (
        "committed_bytes_commit",
        "committed_bytes",
        Some(("kind", "commit")),
    ),
    (
        "committed_bytes_refs",
        "committed_bytes",
        Some(("kind", "refs")),
    ),
    (
        "committed_bytes_other",
        "committed_bytes",
        Some(("kind", "other")),
    ),
    (
        "lost_resent_bytes",
        "lost_bytes",
        Some(("reason", "resent")),
    ),
    ("lost_cut_bytes", "lost_bytes", Some(("reason", "cut"))),
    ("abandoned_bytes", "abandoned_bytes", None),
    (
        "not_a_cut_lease_bytes",
        "not_a_cut_bytes",
        Some(("source", "lease")),
    ),
    (
        "not_a_cut_publish_bytes",
        "not_a_cut_bytes",
        Some(("source", "publish")),
    ),
    (
        "put_bytes_sdk_extra_cut",
        "put_bytes_sdk_extra",
        Some(("bucket", "cut")),
    ),
    (
        "put_bytes_sdk_extra_not_a_cut",
        "put_bytes_sdk_extra",
        Some(("bucket", "not_a_cut")),
    ),
    ("put_sdk_interceptor", "put_sdk_interceptor", None),
    ("last_cut", "last_cut", None),
    (
        "last_cut_bytes_segment",
        "last_cut_bytes",
        Some(("kind", "segment")),
    ),
    (
        "last_cut_bytes_node",
        "last_cut_bytes",
        Some(("kind", "node")),
    ),
    (
        "last_cut_bytes_commit",
        "last_cut_bytes",
        Some(("kind", "commit")),
    ),
    (
        "last_cut_bytes_refs",
        "last_cut_bytes",
        Some(("kind", "refs")),
    ),
    (
        "last_cut_bytes_other",
        "last_cut_bytes",
        Some(("kind", "other")),
    ),
];

/// The metric of `key` (without `skyzfs_`, and without `_total` for a
/// counter) and its label besides the volume, if any.
pub fn metric_of(key: &'static str) -> (&'static str, Option<(&'static str, &'static str)>) {
    PUT_BYTES_METRICS
        .iter()
        .find(|(k, _, _)| *k == key)
        .map_or((key, None), |(_, metric, label)| (*metric, *label))
}

/// The keys and values of `status`, in `status`'s order where it prints
/// them, for the metrics endpoint: every field of the file, whatever its
/// version (a part an older file does not have reads as it would from a
/// file of this version that holds zeros there), and no line that
/// `status` makes from more than the file (`state`, `device`, `upload`,
/// `age_ms`, `stop_forced`, `cache_since_cut`, `counters` and the
/// failure note's).
pub fn keys(status: &Status) -> Vec<(&'static str, Value)> {
    let mut keys: Vec<(&'static str, Value)> = Vec::new();
    let n = |keys: &mut Vec<_>, key, value: u64| keys.push((key, Value::Number(value)));
    let hex = |bytes: &[u8; 16]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let c = &status.counters;
    let shown = &status.shown;
    n(&mut keys, "status_version", u64::from(status.version));
    n(&mut keys, "pid", u64::from(status.pid));
    n(&mut keys, "queues", u64::from(status.queues));
    n(&mut keys, "depth", u64::from(status.depth));
    keys.push(("boot", Value::Text(hex(&status.boot))));
    keys.push(("identity", Value::Text(hex(&status.identity))));
    n(&mut keys, "written_ms", status.written_ms);
    for (key, value) in [
        ("reads", c.reads),
        ("writes", c.writes),
        ("flushes", c.flushes),
        ("discards", c.discards),
        ("write_zeroes", c.write_zeroes),
        ("refused", c.refused),
        ("held", c.in_flight),
        ("held_max", c.in_flight_max),
    ] {
        n(&mut keys, key, value);
    }
    let upload = shown.upload.unwrap_or_default();
    for (key, value) in PUT_BYTES_KEYS
        .iter()
        .zip(put_bytes_shown(&upload.bytes.unwrap_or_default()))
    {
        n(&mut keys, key, value);
    }
    n(&mut keys, "commands_aborted", c.commands_aborted);
    n(&mut keys, "commands_failed", c.commands_failed);
    keys.push((
        "last_command_failure",
        Value::Signed(i64::from(c.last_command_failure)),
    ));
    n(&mut keys, "stop_left", c.stop_left);
    n(&mut keys, "first_write_copies", status.first_write_copies);
    n(&mut keys, "status_write_failures", status.failures);
    n(&mut keys, "start_ms", status.start_ms);
    keys.push((
        "zeroes_applied",
        Value::Coded(shown.zeroes.code(), shown.zeroes.word()),
    ));
    let cuts = shown.cuts.unwrap_or_default();
    n(&mut keys, "cuts", cuts.count);
    n(
        &mut keys,
        "cut_group",
        cuts.newest.map_or(0, |cut| cut.group),
    );
    keys.push((
        "cut_opens",
        match cuts.newest {
            None => Value::Coded(0, "none"),
            Some(cut) if cut.itself => Value::Coded(1, "itself"),
            Some(_) => Value::Coded(2, "rewind"),
        },
    ));
    for (key, value) in PUMP_KEYS.iter().zip(pump_fields(&shown.pump)) {
        n(&mut keys, key, value);
    }
    let q = shown.io_queue.unwrap_or_default();
    for (key, value) in [
        ("io_threads", q.threads),
        ("io_in_flight", q.in_flight),
        ("io_waiting", q.waiting),
        ("io_waited", q.waited),
        ("io_in_flight_max", q.in_flight_max),
        ("io_waiting_max", q.waiting_max),
    ] {
        n(&mut keys, key, value);
    }
    let held = shown.held.unwrap_or_default();
    keys.push((
        "cut_state",
        Value::Coded(held.state.code(), held.state.said()),
    ));
    for (key, value) in [
        ("cuts_held", held.held),
        ("cut_copied_bytes", held.copied),
        ("cut_bound_bytes", held.bound),
        ("cuts_abandoned", held.abandoned),
        ("cuts_replaced", held.replaced.unwrap_or(0)),
    ] {
        n(&mut keys, key, value);
    }
    let holes = held.holes.unwrap_or_default();
    keys.push((
        "cut_holes",
        Value::Coded(holes.state.code(), holes.state.said()),
    ));
    n(&mut keys, "cut_hole_chunks", holes.chunks);
    let discards = shown.discards.unwrap_or_default();
    for (key, value) in [
        ("discard_ops", discards.ops),
        ("discard_blocks", discards.blocks),
        ("discard_start_whole", discards.start_whole),
    ] {
        n(&mut keys, key, value);
    }
    for (key, value) in shown.imports.unwrap_or_default().fields() {
        n(&mut keys, key, value);
    }
    let intent = shown.intent.unwrap_or_default();
    keys.push((
        "intent_state",
        Value::Coded(intent.state.code(), intent.state.said()),
    ));
    for (key, value) in [
        ("intent_region_bytes", intent.region_bytes),
        ("intent_regions", intent.regions),
        ("intent_named", intent.named),
        ("intent_named_at_start", intent.named_at_start),
        ("intent_syncs", intent.syncs.count),
        ("intent_sync_ns", intent.syncs.sum_ns),
        ("intent_sync_max_ns", intent.syncs.max_ns),
        ("intent_waits", intent.waits),
    ] {
        n(&mut keys, key, value);
    }
    let header = intent.header.unwrap_or_default();
    keys.push((
        "intent_header_sync",
        if header.on {
            Value::Coded(1, "on")
        } else {
            Value::Coded(0, "off")
        },
    ));
    for (key, value) in [
        ("intent_header_syncs", header.syncs.count),
        ("intent_header_sync_ns", header.syncs.sum_ns),
        ("intent_header_sync_max_ns", header.syncs.max_ns),
    ] {
        n(&mut keys, key, value);
    }
    keys.push((
        "upload_state",
        Value::Coded(upload.state.code(), upload.state.said()),
    ));
    n(&mut keys, "upload_cut", upload.cut);
    n(&mut keys, "upload_wait_ms", upload.wait_ms);
    keys.push(("upload_why", Value::Text(upload.why.said())));
    keys.push((
        "lease",
        Value::Coded(upload.lease.code(), upload.lease.said()),
    ));
    keys.push(("lease_holder", Value::Text(upload.holder.said())));
    n(&mut keys, "lease_epoch", upload.epoch);
    n(&mut keys, "lease_expires_unix_ms", upload.expires_unix_ms);
    let f = &upload.figures;
    for (key, value) in [
        ("uploaded", f.uploaded),
        ("uploaded_whole", f.uploaded_whole),
        ("upload_blocks", f.blocks),
        ("upload_found_committed", f.found_committed),
        ("upload_committed_gone", f.not_held),
        ("upload_committed_named", f.named),
        ("upload_committed_kept", f.kept),
        ("upload_mismatches", f.mismatches),
        ("upload_abandoned_at_mismatch", f.abandoned_at_mismatch),
        ("upload_cuts_lost", f.lost),
        ("upload_given_up", f.gave_up),
        ("upload_errors", f.errors),
        ("upload_zero_blocks", f.zero_blocks.unwrap_or(0)),
        (
            "upload_discard_saved_blocks",
            f.discard_saved_blocks.unwrap_or(0),
        ),
        ("upload_discard_holes", f.discard_holes.unwrap_or(0)),
    ] {
        n(&mut keys, key, value);
    }
    keys.push((
        "upload_checked",
        Value::Coded(upload.checked.code(), upload.checked.said()),
    ));
    keys.push((
        "upload_rule",
        Value::Coded(upload.rule.code(), upload.rule.said()),
    ));
    keys.push(("upload_last_error", Value::Text(upload.last_error.said())));
    for (key, value) in [
        ("upload_not_offered", f.not_offered.unwrap_or(0)),
        ("upload_cuts_lost_whole", f.lost_whole.unwrap_or(0)),
        ("upload_bases_advanced", f.bases_advanced.unwrap_or(0)),
    ] {
        n(&mut keys, key, value);
    }
    let eviction = f.eviction.unwrap_or_default();
    keys.push((
        "upload_eviction",
        Value::Coded(eviction.code(), eviction.said()),
    ));
    let p = upload.publish.unwrap_or_default();
    for (key, value) in [
        ("publish_accepted", p.accepted),
        ("publish_published", p.published),
        ("publish_found", p.found),
        ("publish_refused", p.refused),
        ("publish_expired", p.expired),
        ("publish_withdrawn", p.withdrawn),
        ("publish_pending", p.pending),
    ] {
        n(&mut keys, key, value);
    }
    keys.push(("publish_oldest", Value::Text(p.oldest.said())));
    n(&mut keys, "publish_oldest_ms", p.oldest_ms);
    keys.push(("publish_last", Value::Text(p.last.said())));
    n(&mut keys, "publish_last_cut", p.last_cut);
    n(&mut keys, "publish_last_group", p.last_group);
    let r = p.retires.unwrap_or_default();
    for (key, value) in [
        ("publish_retired", r.retired),
        ("publish_retire_gone", r.gone),
        ("publish_retire_other", r.other),
    ] {
        n(&mut keys, key, value);
    }
    let sweeps = upload.sweeps.unwrap_or_default();
    for (i, key) in SWEEP_KEYS.iter().enumerate() {
        keys.push((key, sweeps.value(i)));
    }
    let channel = shown.channel.unwrap_or_default();
    keys.push((
        "control",
        Value::Coded(channel.state.code(), channel.state.said()),
    ));
    for (key, value) in [
        ("control_answered", channel.answered),
        ("control_peer", channel.peer),
        ("control_malformed", channel.malformed),
        ("control_hung_up", channel.hung_up.unwrap_or(0)),
    ] {
        n(&mut keys, key, value);
    }
    let cache = shown.cache.unwrap_or_default();
    for (key, value) in CACHE_KEYS.iter().zip(cache_fields(&cache)) {
        let coded = |hold: HoldShown| Value::Coded(hold.code(), hold.said());
        keys.push((
            key,
            match *key {
                "cache_hold" => coded(cache.hold),
                "cache_hydrate_hold" => coded(cache.hydrate_hold),
                "cache_hydrate" => Value::Coded(cache.hydrate.code(), cache.hydrate.said()),
                _ => Value::Number(value),
            },
        ));
    }
    let encryption = shown.encryption.unwrap_or_default();
    for (key, value) in ENCRYPTION_KEYS.iter().zip(encryption.fields) {
        n(&mut keys, key, value);
    }
    keys
}

/// The metrics endpoint's text of `status` (M4.1 part B;
/// `docs/skyzfs-m4-metrics-plan.md` §3), in the text exposition format,
/// version 0.0.4: each key of [`keys`] by what [`KINDS`] says of it, as
/// `skyzfs_<key>` with the label `volume="<volume>"` (a counter's name
/// ends in `_total`; an enumeration's code is its value, and
/// `skyzfs_<key>_info` with `value="<word>"` is 1; a text is not exposed);
/// the bytes PUT under the plan's names and labels ([`metric_of`]); and
/// the start token, where known, as the label `start` of
/// `skyzfs_start_info`, never as a value. A key that [`KINDS`] does not
/// name, or whose value is not of its kind, is left out. Values and units
/// are the status file's.
pub fn exposition(status: &Status, volume: &str, start: Option<[u8; 16]>) -> String {
    use skyzfs_control::metrics::{Exposition, Type};
    let mut text = Exposition::new();
    if let Some(start) = start {
        let hex: String = start.iter().map(|b| format!("{b:02x}")).collect();
        text.sample(
            "skyzfs_start_info",
            Type::Gauge,
            &[("volume", volume), ("start", &hex)],
            1,
        );
    }
    for (key, value) in keys(status) {
        let Some(kind) = kind_of(key) else {
            continue;
        };
        let (metric, label) = metric_of(key);
        let mut labels = vec![("volume", volume)];
        labels.extend(label);
        match (kind, value) {
            (Kind::Counter, Value::Number(v)) => {
                text.sample(&format!("skyzfs_{metric}_total"), Type::Counter, &labels, v);
            }
            (Kind::Gauge, Value::Number(v)) => {
                text.sample(&format!("skyzfs_{metric}"), Type::Gauge, &labels, v);
            }
            (Kind::Gauge, Value::Signed(v)) => {
                text.sample(&format!("skyzfs_{metric}"), Type::Gauge, &labels, v);
            }
            (Kind::Enumeration, Value::Coded(code, word)) => {
                text.sample(&format!("skyzfs_{metric}"), Type::Gauge, &labels, code);
                labels.push(("value", word));
                text.sample(&format!("skyzfs_{metric}_info"), Type::Gauge, &labels, 1);
            }
            _ => {}
        }
    }
    text.text()
}

#[cfg(test)]
mod tests;
