# Kernel runs read (agent rig, part rt and the tip's other parts)

Counts of the result lines in each job's log (ok / FAILED / ERROR / CAUGHT / INFO) and the recorder's 'worst exit'.

```
46747769906  the agent through skyzfsd, a1, ubuntu-26.04      ok=150 FAILED=0 ERROR=0 CAUGHT=1 INFO=39 done: worst exit 0
46747769906  the agent through skyzfsd, f, ubuntu-26.04       ok=21 FAILED=0 ERROR=0 CAUGHT=0 INFO=7 done: worst exit 0
46747769906  the agent through skyzfsd, fz, ubuntu-26.04      ok=21 FAILED=0 ERROR=0 CAUGHT=0 INFO=7 done: worst exit 0
46747769906  the agent through skyzfsd, rt, ubuntu-26.04      ok=114 FAILED=0 ERROR=0 CAUGHT=2 INFO=3 done: worst exit 0
46747769906  the agent through skyzfsd, r, ubuntu-26.04       ok=99 FAILED=0 ERROR=0 CAUGHT=1 INFO=10 done: worst exit 0
46747769906  the agent through skyzfsd, d, ubuntu-26.04       ok=96 FAILED=0 ERROR=0 CAUGHT=1 INFO=15 done: worst exit 0
46747769906  the agent through skyzfsd, a2, ubuntu-26.04      ok=148 FAILED=0 ERROR=0 CAUGHT=1 INFO=38 done: worst exit 0
46747769906  the agent through skyzfsd, k, ubuntu-26.04       ok=1101 FAILED=0 ERROR=0 CAUGHT=1 INFO=119 done: worst exit 0
46744512533  the agent through skyzfsd, rt, ubuntu-26.04      ok=113 FAILED=1 ERROR=0 CAUGHT=2 INFO=3 done: worst exit 1
```

The pull request's own run at the head (46754256545, the same eight parts),
counted with one pattern for every part (result lines `aPART: name: RESULT`;
CAUGHT here counts CAUGHT, CAUGHT_AT_SNAPSHOT and CAUGHT_AT_FILES, where the
table above counted `CAUGHT:` alone, so 3 here is the 1 above):

```
46754256545  a1   ok=150  FAILED=0 ERROR=0 CAUGHT=3 INFO=39  done: worst exit 0
46754256545  a2   ok=148  FAILED=0 ERROR=0 CAUGHT=3 INFO=38  done: worst exit 0
46754256545  d    ok=96   FAILED=0 ERROR=0 CAUGHT=3 INFO=15  done: worst exit 0
46754256545  f    ok=21   FAILED=0 ERROR=0 CAUGHT=0 INFO=7   done: worst exit 0
46754256545  fz   ok=21   FAILED=0 ERROR=0 CAUGHT=0 INFO=7   done: worst exit 0
46754256545  r    ok=99   FAILED=0 ERROR=0 CAUGHT=3 INFO=10  done: worst exit 0
46754256545  rt   ok=114  FAILED=0 ERROR=0 CAUGHT=2 INFO=3   done: worst exit 0
46754256545  k    ok=1082 FAILED=0 ERROR=0 CAUGHT=3 INFO=114 done: worst exit 0
```

k's counts follow how many snapshots its time made (149 node-B pins here,
151 at the tip's dispatch); nothing FAILED or ERROR in either.

## Z in the negative control (46744512533: the rig and check of 0587e42, the agent before #182)

```
aretain: premise_Z_down: ok: [rig] 3 names marked while the store was down, over 4 rounds of run2; retires refused stopped or store
aretain: obs_Z_down: INFO: [server] 10 retire lines while the store was down, over 4 rounds: refused store 10
aretain: pin_Z_record_reads: ok: [server] the record's dump read
aretain: pin_Z_retired_gone: ok: [kernel and server] 9 names retired: no @t of theirs, no ref, no row, not in the record
aretain: pin_Z_kept: ok: [server] 2 names kept: in the record, their refs on the commits printed, pool@t there
aretain: pin_Z_holds: ok: [server] no hold of the agent's left
aretain: premise_Z_status: ok: [rig] the status counts retires, and one daemon served the case
aretain: pin_Z_status: ok: [server] publish_retired 9, publish_retire_gone 0, publish_retire_other 0; 19 retire lines on the commits printed
aretain: pin_Z_one_a_round: FAILED: [server] 10 retires asked while the store was down, over 4 rounds of run2: a retire refused stopped or store did not end the round's retires
aretain: pin_Z_none_while_down: ok: [server] no retire landed and none was said while the store was down
aretain: pin_Z_retired_after: ok: [server] 9 names retired once each, in order, after the store was back
```

## Z and S at the tip (46747769906: 341a702)

```
aretain: pin_S_rounds_held: ok: [server] rounds 2 to 4 ok while skz-20261201T212907Z was held
aretain: premise_S_held: ok: [rig] held after round 1, let go after round 4; skz-20261201T212907Z and skz-20261201T212917Z due while held
aretain: pin_S_record_reads: ok: [server] the record's dump read
aretain: pin_S_retired_gone: ok: [kernel and server] 5 names retired: no @t of theirs, no ref, no row, not in the record
aretain: pin_S_kept: ok: [server] 2 names kept: in the record, their refs on the commits printed, pool@t there
aretain: pin_S_holds: ok: [server] no hold of the agent's left
aretain: premise_S_status: ok: [rig] the status counts retires, and one daemon served the case
aretain: pin_S_status: ok: [server] publish_retired 5, publish_retire_gone 0, publish_retire_other 0; 5 retire lines on the commits printed
aretain: pin_S_stuck: ok: [server] skz-20261201T212907Z stuck (members=5), its ref and row retired
aretain: pin_S_children_first: ok: [kernel and server] left: skzcut/c1@skz-20261201T212907Z, skzcut@skz-20261201T212907Z
aretain: pin_S_said: ok: [server] 1 not-retired reports of skz-20261201T212907Z: zfs destroy skzcut/c1@skz-20261201T212907Z: zfs destroy skzcut/c1@skz-20261201T212907Z: exit 1: cannot destroy snapshot skzcut/c1@skz-20261201T212907Z: it's being held. Run 'zfs holds -r skzcut/c1@skz-20261201T212907Z' t
aretain: pin_S_others_go_on: ok: [server] skz-20261201T212917Z retired in round 4 while skz-20261201T212907Z was stuck
aretain: pin_S_released: ok: [server] skz-20261201T212907Z retired in round 5, the hold let go after round 4
aretain: pin_S_request_log: ok: [server] one retire of skz-20261201T212907Z, answered retired
aretain: premise_Z_down: ok: [rig] 3 names marked while the store was down, over 4 rounds of run2; retires refused stopped or store
aretain: obs_Z_down: INFO: [server] 3 retire lines while the store was down, over 4 rounds: refused store 3
aretain: pin_Z_record_reads: ok: [server] the record's dump read
aretain: pin_Z_retired_gone: ok: [kernel and server] 9 names retired: no @t of theirs, no ref, no row, not in the record
aretain: pin_Z_kept: ok: [server] 2 names kept: in the record, their refs on the commits printed, pool@t there
aretain: pin_Z_holds: ok: [server] no hold of the agent's left
aretain: premise_Z_status: ok: [rig] the status counts retires, and one daemon served the case
aretain: pin_Z_status: ok: [server] publish_retired 9, publish_retire_gone 0, publish_retire_other 0; 12 retire lines on the commits printed
aretain: pin_Z_one_a_round: ok: [server] 3 retires asked over 4 rounds while the store was down, at most one a round
aretain: pin_Z_none_while_down: ok: [server] no retire landed and none was said while the store was down
aretain: pin_Z_retired_after: ok: [server] 9 names retired once each, in order, after the store was back
```
