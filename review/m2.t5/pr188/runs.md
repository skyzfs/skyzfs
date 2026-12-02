# Kernel run read: agent rig, part rt, ubuntu-26.04, at the head 67a8ce0

Run 46779993745, job 143116606290 (pull_request). It started at 00:46:16 and the
recorder ended at 00:57:54 with `done: worst exit 0`. The job concluded success. This is
the first kernel run of case O.

Result lines in the log (`aretain: name: RESULT`), counted:

```
ok=131 FAILED=0 ERROR=0 CAUGHT=3 INFO=3 WAITING=0
```

The three CAUGHT are the controls `ctl_K_keep_3`, `ctl_K_left` and `ctl_O_unforgotten`.
#185's rt had two, K's.

## Case O

```
aretain: premise_O_names: ok: [rig] 2 names published
aretain: premise_O_moved: ok: [rig] snap/skz-20261202T005639Z moved to skz-20261202T005649Z's commit 121b306db5d3
aretain: pin_O_record_reads: ok: [server] the record's dump read
aretain: pin_O_retired_gone: ok: [kernel and server] 6 names retired: no @t of theirs, no ref, no row, not in the record
aretain: pin_O_kept: ok: [server] 2 names kept: in the record, their refs on the commits printed, pool@t there
aretain: pin_O_holds: ok: [server] no hold of the agent's left
aretain: premise_O_status: ok: [rig] the status counts retires, and one daemon served the case
aretain: pin_O_status: ok: [server] publish_retired 6, publish_retire_gone 0, publish_retire_other 1; 7 retire lines on the commits printed
aretain: pin_O_refused_other: ok: [server] one retire of skz-20261202T005639Z, refused other, commit=9ea5881d5f8e found=121b306db5d3: not asked again
aretain: pin_O_stopped: ok: [server] skz-20261202T005639Z stopped by run2 with the daemon's text and by the next process from its record; never retired
aretain: pin_O_kept_while_stopped: ok: [kernel and server] skz-20261202T005639Z kept, retire=other, with 5 snapshots @skz-20261202T005639Z until the person's part
aretain: pin_O_forget_held: ok: [server] refused 8 while a run held the directory
aretain: premise_O_kept: ok: [rig] skz-20261202T005727Z
aretain: pin_O_forget_refused: ok: [server] forget of a name not in the record and of skz-20261202T005727Z (kept): 1
aretain: pin_O_forgotten: ok: [server] forgotten skz-20261202T005639Z with commit 9ea5881d5f8e; the record keeps the rest
aretain: ctl_O_unforgotten: CAUGHT: [check] the record before the forget judged as the record after it: the record keeps skz-20261202T005639Z among the names published
aretain: pin_O_ref_untouched: ok: [server] snap/skz-20261202T005639Z and its row as node B moved them
aretain: pin_O_run_after: ok: [server] 2 rounds ok after the forget; none names skz-20261202T005639Z on either output, nor the record after it
```

## What the artifact of case O shows (agent-rig-ubuntu-26.04-rt)

### The move, run2 and held

- `moved.txt`: `snap moved skz-...005639Z 9ea5881d... 121b306d...`.
- `row-moved.txt` and the row after the case are the same: the ref is on 121b306d with
  generation 1. The row still says commit 9ea5881d, group 482, because node B moves only
  the ref.
- run2's first line, before round 1:
  `stopped skz-...005639Z retire refused other: snap/T names commit 121b306d..., not the request's; it is left as it is`.
  `T` is literal in the daemon's text. run2 had 3 rounds, all ok. t2 (005649Z) was
  retired in its round 1.
- held's first line:
  `stopped skz-...005639Z retire refused other: snap/skz-...005639Z names another commit than this publish's; the local snapshot is kept`.
  held had 2 rounds, both ok.

### The forgets

| Forget | Exit | stdout | stderr |
|---|---|---|---|
| `forget-held` | 8 | empty | "another agent holds the record in ..." |
| `forget-absent` | 1 | — | "forget skz-no-such-name: not in the record; forget takes only a name stopped `other`" |
| `forget-kept` | 1 | — | "... published and kept by `run`'s retention, or past --keep and not marked yet; ..." |
| `forget` | 0 | the exact line | — |

### The record before and after the forget

- `stopped-dump.txt` holds `volume`, `enrolled`, and three `published` lines: t1 with
  `retire=other`, then 005717Z and 005727Z with `retire=-`. No publish was under way.
- `forgotten-dump.txt` is the same text less t1's `published` line. An exact comparison
  (G1) holds on this run.

### The run after

Two rounds, both ok. It retired 005717Z and 005727Z, the kept name. Its stderr is empty.

## Z on this head (TG1)

```
aretain: premise_Z_down: ok: [rig] 3 names marked while the store was down, over 4 rounds of run2; retires refused stopped or store
aretain: obs_Z_down: INFO: [server] 3 retire lines while the store was down, over 4 rounds: refused store 3
aretain: pin_Z_one_a_round: ok: [server] 3 retires asked over 4 rounds while the store was down, 3 of them ok before the SIGTERM: one a round
aretain: pin_Z_none_while_down: ok: [server] no retire landed and none was said while the store was down
aretain: pin_Z_retired_after: ok: [server] 9 names retired once each, in order, after the store was back
```

`Z/run2.rounds.tsv` against `Z/run2.term-at`:

| Round | Stamp (s) | Relative to the TERM |
|---|---|---|
| 1 | 1796172860.179889 | before |
| 2 | 1796172869.220607 | before |
| 3 | 1796172878.580534 | 0.11 ms before |
| TERM | 1796172878.580644 | — |
| 4 | 1796172878.842066 | after; `took_ms=61`, asked none |

For #185's tip the same shape held: 3 retires over 3 ok rounds before the TERM
(../pr185/runs.md).
